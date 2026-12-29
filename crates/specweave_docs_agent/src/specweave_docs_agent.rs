//! The documentation tools for agents: native tools for the built-in agent, and the
//! `specweave-docs` MCP server for external agents (Claude Agent, Codex). Both take their text
//! from `specweave_docs::tools`.

use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

use agent::{AgentTool, ToolCallEventStream, ToolInput};
use agent_client_protocol::v2::schema as acp;
use anyhow::Result;
use context_server::ContextServerCommand;
use gpui::{App, AsyncApp, Entity, SharedString, Task};
use project::{
    context_server_store::registry::{ContextServerDescriptor, ContextServerDescriptorRegistry},
    worktree_store::WorktreeStore,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specweave_docs::{refs::LicenseClass, tools};
use specweave_docs_ui::{DocsStore, RefsStore};

/// The id of the MCP server, also the key of its entry in `context_servers` of the default
/// settings: external agents only receive servers that the settings list.
const MCP_SERVER_ID: &str = "specweave-docs";
const MCP_SERVER_EXECUTABLE: &str = "specweave-docs-mcp";
/// The code the agents may read in the code libraries. Until the roles say which libraries each
/// agent may read (lot 6c), every agent sees permissive code only, so that copyleft code never
/// reaches the agent that implements.
pub const REFS_MAX_CLASS: LicenseClass = LicenseClass::Permissive;

pub fn init(cx: &mut App) {
    agent::register_additional_tools(cx, |thread, cx| {
        thread.add_tool(DocsExtractTool);
        thread.add_tool(DocsSearchTool);
        thread.add_tool(DocsReadPageTool);
        if RefsStore::is_configured(cx) {
            thread.add_tool(RefsSearchTool);
            thread.add_tool(RefsReadTool);
        }
    });
    register_mcp_server(cx);
}

/// Registers `specweave-docs-mcp`, shipped next to the SpecWeave executable, so that every
/// agent session receives it.
fn register_mcp_server(cx: &mut App) {
    let index = DocsStore::global(cx).read(cx).index_path().to_path_buf();
    let command = std::env::current_exe()
        .ok()
        .and_then(|executable| mcp_server_command(executable.parent()?, &index));
    match command {
        Some(command) => register_mcp_server_command(command, cx),
        None => log::warn!(
            "{MCP_SERVER_EXECUTABLE} is not next to the SpecWeave executable: external agents will not see the documentation library"
        ),
    }
}

fn mcp_server_command(directory: &Path, index: &Path) -> Option<ContextServerCommand> {
    let executable = directory.join(format!(
        "{MCP_SERVER_EXECUTABLE}{}",
        std::env::consts::EXE_SUFFIX
    ));
    executable.is_file().then(|| ContextServerCommand {
        path: executable,
        args: vec!["--index".to_string(), index.to_string_lossy().into_owned()],
        env: None,
        timeout: None,
    })
}

/// `command` with the indexes of the code libraries, which the server serves as permissive code
/// only, like the built-in agent ([`REFS_MAX_CLASS`]).
fn with_code_indexes(
    mut command: ContextServerCommand,
    indexes: &[PathBuf],
) -> ContextServerCommand {
    for index in indexes {
        command.args.push("--refs".to_string());
        command.args.push(index.to_string_lossy().into_owned());
    }
    command
}

fn register_mcp_server_command(command: ContextServerCommand, cx: &mut App) {
    ContextServerDescriptorRegistry::default_global(cx).update(cx, |registry, cx| {
        registry.register_context_server_descriptor(
            MCP_SERVER_ID.into(),
            Arc::new(DocsMcpServer { command }),
            cx,
        );
    });
}

struct DocsMcpServer {
    command: ContextServerCommand,
}

impl ContextServerDescriptor for DocsMcpServer {
    /// The command as the settings are when an agent starts the server, so that it serves the
    /// code libraries configured then.
    fn command(
        &self,
        _worktree_store: Entity<WorktreeStore>,
        cx: &AsyncApp,
    ) -> Task<Result<ContextServerCommand>> {
        let indexes = cx.update(|cx| {
            RefsStore::try_global(cx)
                .map(|store| store.read(cx).index_paths())
                .unwrap_or_default()
        });
        Task::ready(Ok(with_code_indexes(self.command.clone(), &indexes)))
    }

    fn configuration(
        &self,
        _worktree_store: Entity<WorktreeStore>,
        _cx: &AsyncApp,
    ) -> Task<Result<Option<extension::ContextServerConfiguration>>> {
        Task::ready(Ok(None))
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocsExtractToolInput {
    /// The question, in the words of the manuals, for example `microcode update header fields`.
    pub question: String,
    /// Only documents of this vendor, for example `Intel` or `AMD`.
    #[serde(default)]
    pub vendor: Option<String>,
    /// How many paragraphs to match (default 12, at most 40); tables and continuations of the
    /// matched paragraphs come on top.
    #[serde(default)]
    pub limit: Option<u32>,
}

pub struct DocsExtractTool;

impl AgentTool for DocsExtractTool {
    type Input = DocsExtractToolInput;
    type Output = String;

    const NAME: &'static str = tools::EXTRACT_TOOL_NAME;

    fn description() -> SharedString {
        tools::EXTRACT_TOOL_DESCRIPTION.into()
    }

    fn kind() -> acp::ToolKind {
        acp::ToolKind::Search
    }

    fn initial_title(
        &self,
        input: Result<Self::Input, serde_json::Value>,
        _cx: &mut App,
    ) -> SharedString {
        match input {
            Ok(input) => format!("Extract documentation for “{}”", input.question).into(),
            Err(_) => "Extract documentation".into(),
        }
    }

    fn run(
        self: Arc<Self>,
        input: ToolInput<Self::Input>,
        _event_stream: ToolCallEventStream,
        cx: &mut App,
    ) -> Task<Result<Self::Output, Self::Output>> {
        let store = DocsStore::global(cx);
        cx.spawn(async move |cx| {
            let input = input.recv().await.map_err(|error| error.to_string())?;
            store
                .read_with(cx, |store, cx| {
                    let models = store.models();
                    store.read_index(cx, move |index| {
                        let mut models = models
                            .lock()
                            .map_err(|_| anyhow::anyhow!("the local models are unavailable"))?;
                        let help = models.help(index, &input.question);
                        tools::extract(index, &input.question, input.vendor, input.limit, help)
                    })
                })
                .await
                .map_err(|error| format!("{error:#}"))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocsSearchToolInput {
    /// The words to search for, for example `microcode update header` or `"extended signature table"`.
    pub query: String,
    /// Only documents of this vendor, for example `Intel` or `AMD`.
    #[serde(default)]
    pub vendor: Option<String>,
    /// How many results to return (default 10, at most 30).
    #[serde(default)]
    pub limit: Option<u32>,
}

pub struct DocsSearchTool;

impl AgentTool for DocsSearchTool {
    type Input = DocsSearchToolInput;
    type Output = String;

    const NAME: &'static str = tools::SEARCH_TOOL_NAME;

    fn description() -> SharedString {
        tools::SEARCH_TOOL_DESCRIPTION.into()
    }

    fn kind() -> acp::ToolKind {
        acp::ToolKind::Search
    }

    fn initial_title(
        &self,
        input: Result<Self::Input, serde_json::Value>,
        _cx: &mut App,
    ) -> SharedString {
        match input {
            Ok(input) => format!("Search documentation for “{}”", input.query).into(),
            Err(_) => "Search documentation".into(),
        }
    }

    fn run(
        self: Arc<Self>,
        input: ToolInput<Self::Input>,
        _event_stream: ToolCallEventStream,
        cx: &mut App,
    ) -> Task<Result<Self::Output, Self::Output>> {
        let store = DocsStore::global(cx);
        cx.spawn(async move |cx| {
            let input = input.recv().await.map_err(|error| error.to_string())?;
            store
                .read_with(cx, |store, cx| {
                    store.read_index(cx, move |index| {
                        tools::search(index, &input.query, input.vendor, input.limit)
                    })
                })
                .await
                .map_err(|error| format!("{error:#}"))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocsReadPageToolInput {
    /// The document id from `docs_search`: a catalog id such as `intel-sdm-vol3a`, or a path
    /// such as `docs/adr/ADR-9101.md`.
    pub id: String,
    /// The page of a PDF, or the section number of a Markdown document, starting at 1.
    pub page: u32,
}

pub struct DocsReadPageTool;

impl AgentTool for DocsReadPageTool {
    type Input = DocsReadPageToolInput;
    type Output = String;

    const NAME: &'static str = tools::READ_PAGE_TOOL_NAME;

    fn description() -> SharedString {
        tools::READ_PAGE_TOOL_DESCRIPTION.into()
    }

    fn kind() -> acp::ToolKind {
        acp::ToolKind::Read
    }

    fn initial_title(
        &self,
        input: Result<Self::Input, serde_json::Value>,
        _cx: &mut App,
    ) -> SharedString {
        match input {
            Ok(input) => format!("Read {} page {}", input.id, input.page).into(),
            Err(_) => "Read documentation page".into(),
        }
    }

    fn run(
        self: Arc<Self>,
        input: ToolInput<Self::Input>,
        _event_stream: ToolCallEventStream,
        cx: &mut App,
    ) -> Task<Result<Self::Output, Self::Output>> {
        let store = DocsStore::global(cx);
        cx.spawn(async move |cx| {
            let input = input.recv().await.map_err(|error| error.to_string())?;
            store
                .read_with(cx, |store, cx| {
                    store.read_index(cx, move |index| {
                        tools::read_page(index, &input.id, input.page)
                    })
                })
                .await
                .map_err(|error| format!("{error:#}"))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RefsSearchToolInput {
    /// A name of a function, type, macro, register or constant (`xhci_ring_alloc`,
    /// `XhcCreateUsbHc`), words of such names (`create usb`) or words of the code and comments.
    pub query: String,
    /// Only this entry of the code libraries, by its id.
    #[serde(default)]
    pub entry: Option<String>,
    /// How many results to return (default 10, at most 30).
    #[serde(default)]
    pub limit: Option<u32>,
}

pub struct RefsSearchTool;

impl AgentTool for RefsSearchTool {
    type Input = RefsSearchToolInput;
    type Output = String;

    const NAME: &'static str = tools::REFS_SEARCH_TOOL_NAME;

    fn description() -> SharedString {
        tools::REFS_SEARCH_TOOL_DESCRIPTION.into()
    }

    fn kind() -> acp::ToolKind {
        acp::ToolKind::Search
    }

    fn initial_title(
        &self,
        input: Result<Self::Input, serde_json::Value>,
        _cx: &mut App,
    ) -> SharedString {
        match input {
            Ok(input) => format!("Search reference code for “{}”", input.query).into(),
            Err(_) => "Search reference code".into(),
        }
    }

    fn run(
        self: Arc<Self>,
        input: ToolInput<Self::Input>,
        _event_stream: ToolCallEventStream,
        cx: &mut App,
    ) -> Task<Result<Self::Output, Self::Output>> {
        let store = RefsStore::global(cx);
        cx.spawn(async move |cx| {
            let input = input.recv().await.map_err(|error| error.to_string())?;
            store
                .read_with(cx, |store, cx| {
                    store.read_indexes(cx, move |indexes| {
                        tools::refs_search(
                            indexes,
                            &input.query,
                            input.entry,
                            REFS_MAX_CLASS,
                            input.limit,
                        )
                    })
                })
                .await
                .map_err(|error| format!("{error:#}"))
        })
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct RefsReadToolInput {
    /// The entry id from `refs_search`, such as `edk2-xhci`.
    pub entry: String,
    /// The path of the file within the entry, as `refs_search` gives it.
    pub path: String,
    /// The first line to read, starting at 1.
    pub start: u32,
    /// The last line to read; without it, the whole function, type or macro that `start` is in.
    #[serde(default)]
    pub end: Option<u32>,
}

pub struct RefsReadTool;

impl AgentTool for RefsReadTool {
    type Input = RefsReadToolInput;
    type Output = String;

    const NAME: &'static str = tools::REFS_READ_TOOL_NAME;

    fn description() -> SharedString {
        tools::REFS_READ_TOOL_DESCRIPTION.into()
    }

    fn kind() -> acp::ToolKind {
        acp::ToolKind::Read
    }

    fn initial_title(
        &self,
        input: Result<Self::Input, serde_json::Value>,
        _cx: &mut App,
    ) -> SharedString {
        match input {
            Ok(input) => format!("Read {} {} line {}", input.entry, input.path, input.start).into(),
            Err(_) => "Read reference code".into(),
        }
    }

    fn run(
        self: Arc<Self>,
        input: ToolInput<Self::Input>,
        _event_stream: ToolCallEventStream,
        cx: &mut App,
    ) -> Task<Result<Self::Output, Self::Output>> {
        let store = RefsStore::global(cx);
        cx.spawn(async move |cx| {
            let input = input.recv().await.map_err(|error| error.to_string())?;
            store
                .read_with(cx, |store, cx| {
                    store.read_indexes(cx, move |indexes| {
                        tools::refs_read(
                            indexes,
                            &input.entry,
                            &input.path,
                            input.start,
                            input.end,
                            REFS_MAX_CLASS,
                        )
                    })
                })
                .await
                .map_err(|error| format!("{error:#}"))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use context_server::{ContextServer, ContextServerId, test::create_fake_transport};
    use fs::FakeFs;
    use gpui::TestAppContext;
    use project::Project;
    use settings::{Settings as _, SettingsStore};
    use util::path;

    /// The built-in agent has the documentation tools natively, so the default profiles leave
    /// the MCP copies of them off.
    #[gpui::test]
    fn default_profiles_skip_the_mcp_copies(cx: &mut gpui::App) {
        let settings = SettingsStore::test(cx);
        cx.set_global(settings);
        let agent = agent_settings::AgentSettings::get_global(cx);
        for profile in ["write", "ask"] {
            let profile = &agent.profiles[&agent_settings::AgentProfileId(profile.into())];
            for tool in [
                tools::EXTRACT_TOOL_NAME,
                tools::SEARCH_TOOL_NAME,
                tools::READ_PAGE_TOOL_NAME,
                tools::REFS_SEARCH_TOOL_NAME,
                tools::REFS_READ_TOOL_NAME,
            ] {
                assert!(!profile.is_context_server_tool_enabled(MCP_SERVER_ID, tool));
                assert!(profile.tools.get(tool).copied().unwrap_or(false));
            }
        }
    }

    #[test]
    fn the_command_points_at_the_executable_next_to_specweave() {
        let directory = tempfile::tempdir().expect("temporary directory");
        let index = Path::new("index.db");
        assert_eq!(mcp_server_command(directory.path(), index), None);

        let executable = directory.path().join(format!(
            "specweave-docs-mcp{}",
            std::env::consts::EXE_SUFFIX
        ));
        std::fs::write(&executable, b"").expect("executable");
        let command = mcp_server_command(directory.path(), index).expect("command");
        assert_eq!(command.path, executable);
        assert_eq!(
            command.args,
            vec!["--index".to_string(), "index.db".to_string()]
        );
        let with_refs = with_code_indexes(
            command,
            &[PathBuf::from("refs/a.db"), PathBuf::from("refs/b.db")],
        );
        assert_eq!(
            with_refs.args,
            [
                "--index",
                "index.db",
                "--refs",
                "refs/a.db",
                "--refs",
                "refs/b.db"
            ]
        );
    }

    /// External agents receive the servers that `configured_server_ids` lists; the default
    /// settings entry and the registered command together put `specweave-docs` there.
    #[gpui::test]
    async fn projects_configure_the_docs_server(cx: &mut TestAppContext) {
        cx.update(|cx| {
            let settings = SettingsStore::test(cx);
            cx.set_global(settings);
        });
        let command = ContextServerCommand {
            path: path!("/opt/specweave/specweave-docs-mcp").into(),
            args: vec!["--index".into(), path!("/data/index.db").into()],
            env: None,
            timeout: None,
        };
        let fs = FakeFs::new(cx.executor());
        fs.insert_tree(path!("/test"), serde_json::json!({})).await;
        let project = Project::test(fs, [path!("/test").as_ref()], cx).await;
        let store = project.read_with(cx, |project, _| project.context_server_store());
        let executor = cx.executor();
        store.update(cx, |store, _| {
            store.set_context_server_factory(Box::new(move |id, _| {
                Arc::new(ContextServer::new(
                    id.clone(),
                    Arc::new(create_fake_transport(id.0.to_string(), executor.clone())),
                ))
            }));
        });
        // Registered after the fake transport is in place, so no real process starts.
        cx.update(|cx| register_mcp_server_command(command.clone(), cx));
        cx.run_until_parked();

        store.read_with(cx, |store, _| {
            let id = ContextServerId(MCP_SERVER_ID.into());
            assert!(store.configured_server_ids().contains(&id));
            let configuration = store.configuration_for_server(&id).expect("configuration");
            assert_eq!(configuration.command(), Some(&command));
        });
    }
}
