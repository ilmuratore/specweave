//! The documentation tools of the built-in agent. Their text comes from
//! `specweave_docs::tools`, shared with the MCP server used by external agents.

use std::sync::Arc;

use agent::{AgentTool, ToolCallEventStream, ToolInput};
use agent_client_protocol::v2::schema as acp;
use anyhow::Result;
use gpui::{App, SharedString, Task};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specweave_docs::tools;
use specweave_docs_ui::DocsStore;

pub fn init(cx: &mut App) {
    agent::register_additional_tools(cx, |thread, _| {
        thread.add_tool(DocsSearchTool);
        thread.add_tool(DocsReadPageTool);
    });
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocsSearchToolInput {
    /// The words to search for, for example `microcode update header` or `"extended signature table"`.
    pub query: String,
    /// Only documents of this vendor, for example `Intel`, `AMD` or `Torven`.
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
