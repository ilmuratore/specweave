//! Passing messages between agents: "send to agent" writes the selected or copied text in the
//! conversation of the agent the maintainer chooses, with the project context of
//! `.specweave/project.md` attached when the conversation is new.

use std::sync::Arc;

use agent_ui::{AgentPanel, NewConversation, ProjectContext, SendResponseToAgent};
use editor::Editor;
use gpui::{
    App, Context, DismissEvent, Entity, EventEmitter, FocusHandle, Focusable, Render, Task,
    WeakEntity, Window, actions,
};
use picker::{Picker, PickerDelegate};
use project::{AgentId, task_store::TaskSettingsLocation};
use settings::Settings as _;
use specweave_docs_ui::{DocsSettings, RefsStore};
use specweave_project::{Project, SkillsReport, load_plugins, wider_code_access};
use ui::{ListItem, ListItemSpacing, prelude::*};
use workspace::{ModalView, Toast, Workspace, notifications::NotificationId};

actions!(
    project,
    [
        /// Writes the text selected in the focused editor, or else the copied one, in the
        /// conversation of an agent you choose, without sending it.
        SendToAgent,
        /// Starts a new conversation with an agent you choose, with the project context.
        NewAgentConversation,
        /// Copies the skills of each role from the documentation library into the folder its
        /// agent reads.
        SyncSkills,
        /// Reads the plugins of the project file again: their skills and tasks.
        ReloadPlugins,
    ]
);

pub fn init(cx: &mut App) {
    cx.observe_new(|workspace: &mut Workspace, _, cx| {
        // The tasks of the plugins, once the folder with the project file is open.
        let project = workspace.project().clone();
        cx.subscribe(&project, |workspace, _, event, cx| {
            if let project::Event::WorktreeAdded(_) = event {
                let project_file = load_project_file(workspace, cx);
                register_plugin_tasks(workspace, project_file.as_ref(), false, cx);
            }
        })
        .detach();
        let project_file = load_project_file(workspace, cx);
        register_plugin_tasks(workspace, project_file.as_ref(), false, cx);
        workspace
            .register_action(|workspace, _: &SendToAgent, window, cx| {
                let Some(text) = text_to_send(workspace, window, cx) else {
                    notify(
                        workspace,
                        "Select some text, or copy it, before sending it to an agent.",
                        cx,
                    );
                    return;
                };
                AgentChooser::open(workspace, Purpose::Send { text, from: None }, window, cx);
            })
            .register_action(|workspace, _: &NewAgentConversation, window, cx| {
                AgentChooser::open(workspace, Purpose::NewConversation, window, cx);
            })
            .register_action(|workspace, _: &SyncSkills, _, cx| {
                let project_file = load_project_file(workspace, cx);
                sync_skills_in_background(workspace, project_file, true, cx);
            })
            .register_action(|workspace, _: &ReloadPlugins, _, cx| {
                let project_file = load_project_file(workspace, cx);
                register_plugin_tasks(workspace, project_file.as_ref(), true, cx);
                sync_skills_in_background(workspace, project_file, true, cx);
            })
            .register_action(|workspace, action: &SendResponseToAgent, window, cx| {
                if action.text.trim().is_empty() {
                    return;
                }
                AgentChooser::open(
                    workspace,
                    Purpose::Send {
                        text: action.text.clone(),
                        from: action.from_agent.clone(),
                    },
                    window,
                    cx,
                );
            });
    })
    .detach();
}

/// The selection in the active editor when the editor has the focus, or else the text on the
/// clipboard: from the agent panel, a selection left in an editor is not what is meant.
fn text_to_send(workspace: &Workspace, window: &Window, cx: &App) -> Option<String> {
    let selected = workspace.active_item_as::<Editor>(cx).and_then(|editor| {
        if !editor.focus_handle(cx).contains_focused(window, cx) {
            return None;
        }
        let editor = editor.read(cx);
        let snapshot = editor.buffer().read(cx).snapshot(cx);
        let selection = editor.selections.newest_anchor();
        let text: String = snapshot
            .text_for_range(selection.start..selection.end)
            .collect();
        (!text.trim().is_empty()).then_some(text)
    });
    selected.or_else(|| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .filter(|text| !text.trim().is_empty())
    })
}

/// The project file of the first folder of the workspace, if it has one; an invalid file is
/// reported.
fn load_project_file(workspace: &mut Workspace, cx: &mut Context<Workspace>) -> Option<Project> {
    let root = workspace
        .project()
        .read(cx)
        .visible_worktrees(cx)
        .next()
        .map(|worktree| worktree.read(cx).abs_path().to_path_buf());
    match root.as_deref().map(Project::load).transpose() {
        Ok(project_file) => project_file.flatten(),
        Err(error) => {
            notify(workspace, &format!("{error:#}"), cx);
            None
        }
    }
}

/// Copies the skills of the project into the folders of its agents, in the background, and
/// reports what changed or failed; `always_report` also reports that nothing changed.
fn sync_skills_in_background(
    workspace: &mut Workspace,
    project_file: Option<Project>,
    always_report: bool,
    cx: &mut Context<Workspace>,
) {
    let Some(project_file) = project_file else {
        if always_report {
            notify(
                workspace,
                "This project has no .specweave/project.md, so it has no skills.",
                cx,
            );
        }
        return;
    };
    // The skills of the documentation library come first, then those of the plugins.
    let (plugins, plugin_problems) = load_plugins(&project_file);
    let mut sources: Vec<std::path::PathBuf> = DocsSettings::get_global(cx)
        .library
        .iter()
        .map(|library| library.join("skills"))
        .collect();
    sources.extend(plugins.into_iter().filter_map(|plugin| plugin.skills));
    if sources.is_empty() {
        if always_report {
            notify(
                workspace,
                "Choose the documentation library with `docs: set library`: the skills are in its `skills` folder, or in the project's plugins.",
                cx,
            );
        }
        return;
    }
    let home = util::paths::home_dir().clone();
    let sync = cx.background_spawn(async move {
        specweave_project::sync_skills(&project_file, &sources, &home).map(|mut report| {
            report.problems.extend(plugin_problems);
            report
        })
    });
    cx.spawn(async move |workspace, cx| {
        let message = match sync.await {
            Ok(report) if report.is_empty() => {
                always_report.then(|| "The agents' skills are up to date.".to_string())
            }
            Ok(report) => Some(describe_skills_report(&report)),
            Err(error) => Some(format!("Updating the agents' skills failed: {error:#}")),
        };
        if let Some(message) = message {
            workspace
                .update(cx, |workspace, cx| notify(workspace, &message, cx))
                .ok();
        }
    })
    .detach();
}

/// Adds the tasks of the project's plugins to the tasks of the project, each plugin's file as a
/// source of its own, and their code libraries to those SpecWeave indexes; `always_report` also
/// reports what was added. A plugin that is gone keeps both until SpecWeave restarts.
fn register_plugin_tasks(
    workspace: &mut Workspace,
    project_file: Option<&Project>,
    always_report: bool,
    cx: &mut Context<Workspace>,
) {
    let Some(project_file) = project_file else {
        return;
    };
    let Some(inventory) = workspace
        .project()
        .read(cx)
        .task_store()
        .read(cx)
        .task_inventory()
        .cloned()
    else {
        return;
    };
    let (plugins, mut problems) = load_plugins(project_file);
    let code_libraries: Vec<std::path::PathBuf> = plugins
        .iter()
        .flat_map(|plugin| plugin.code_libraries.iter().cloned())
        .collect();
    if !code_libraries.is_empty()
        && let Some(store) = RefsStore::try_global(cx)
    {
        store.update(cx, |store, cx| store.add_plugin_roots(code_libraries, cx));
    }
    let mut added = Vec::new();
    for plugin in &plugins {
        let Some(path) = &plugin.tasks else {
            continue;
        };
        let tasks = match std::fs::read_to_string(path) {
            Ok(tasks) => tasks,
            Err(error) => {
                problems.push(format!(
                    "Plugin `{}`: reading {}: {error}",
                    plugin.name,
                    path.display()
                ));
                continue;
            }
        };
        let result = inventory.update(cx, |inventory, _| {
            inventory.update_file_based_tasks(TaskSettingsLocation::Global(path), Some(&tasks))
        });
        match result {
            Ok(()) => added.push(plugin.name.clone()),
            Err(error) => problems.push(format!("Plugin `{}`: {error}", plugin.name)),
        }
    }
    let mut parts = Vec::new();
    if always_report && !added.is_empty() {
        parts.push(format!("Tasks of the plugins: {}.", added.join(", ")));
    }
    parts.extend(problems);
    if !parts.is_empty() {
        notify(workspace, &parts.join(" "), cx);
    }
}

fn describe_skills_report(report: &SkillsReport) -> String {
    let mut parts = Vec::new();
    if !report.installed.is_empty() {
        let skills: Vec<&str> = report
            .installed
            .iter()
            .map(|(skill, _)| skill.as_str())
            .collect();
        parts.push(format!("Skills updated: {}.", skills.join(", ")));
    }
    if !report.removed.is_empty() {
        let skills: Vec<String> = report
            .removed
            .iter()
            .filter_map(|path| path.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .collect();
        parts.push(format!("Skills removed: {}.", skills.join(", ")));
    }
    parts.extend(report.problems.iter().cloned());
    parts.join(" ")
}

fn notify(workspace: &mut Workspace, message: &str, cx: &mut Context<Workspace>) {
    workspace.show_toast(
        Toast::new(NotificationId::unique::<SendToAgent>(), message.to_string()),
        cx,
    );
}

#[derive(Clone)]
enum Purpose {
    /// Sends `text`; `from` is the agent that wrote it, when it is the response of an agent.
    Send {
        text: String,
        from: Option<String>,
    },
    NewConversation,
}

/// One external agent in the chooser.
struct Choice {
    id: AgentId,
    name: SharedString,
    /// Its role in the project file, if it has one.
    role: Option<String>,
}

struct AgentChooser {
    picker: Entity<Picker<AgentChooserDelegate>>,
}

impl AgentChooser {
    fn open(
        workspace: &mut Workspace,
        purpose: Purpose,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) {
        let project = workspace.project().clone();
        let project_file = load_project_file(workspace, cx);
        // Agents read their skills when a conversation starts, which choosing one leads to.
        sync_skills_in_background(workspace, project_file.clone(), false, cx);
        let store = project.read(cx).agent_server_store().read(cx);
        let mut choices: Vec<Choice> = store
            .external_agents()
            .map(|id| Choice {
                id: id.clone(),
                name: store.agent_display_name(id).unwrap_or_else(|| id.0.clone()),
                role: project_file
                    .as_ref()
                    .and_then(|project| project.role_of(&id.0))
                    .map(|(role, _)| role.to_string()),
            })
            .collect();
        // Agents with a role in the project come first.
        choices.sort_by_key(|choice| (choice.role.is_none(), choice.name.clone()));
        if choices.is_empty() {
            notify(workspace, "No external agent is available.", cx);
            return;
        }
        let names: Vec<(String, String)> = choices
            .iter()
            .map(|choice| (choice.id.0.to_string(), choice.name.to_string()))
            .collect();
        let workspace_handle = cx.weak_entity();
        workspace.toggle_modal(window, cx, move |window, cx| {
            let delegate = AgentChooserDelegate {
                chooser: cx.entity().downgrade(),
                workspace: workspace_handle,
                project_file,
                names,
                choices,
                purpose,
                selected_index: 0,
            };
            Self {
                picker: cx.new(|cx| Picker::nonsearchable_uniform_list(delegate, window, cx)),
            }
        });
    }
}

impl Render for AgentChooser {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        v_flex().w(rems(24.)).child(self.picker.clone())
    }
}

impl Focusable for AgentChooser {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.picker.focus_handle(cx)
    }
}

impl EventEmitter<DismissEvent> for AgentChooser {}
impl ModalView for AgentChooser {}

struct AgentChooserDelegate {
    chooser: WeakEntity<AgentChooser>,
    workspace: WeakEntity<Workspace>,
    project_file: Option<Project>,
    /// Agent ids and the names the maintainer sees, for the project context.
    names: Vec<(String, String)>,
    choices: Vec<Choice>,
    purpose: Purpose,
    selected_index: usize,
}

impl AgentChooserDelegate {
    fn new_conversation(&self, agent: &str) -> NewConversation {
        let Some(project) = &self.project_file else {
            return NewConversation::default();
        };
        let name = |id: &str| {
            self.names
                .iter()
                .find(|(known, _)| known == id)
                .map_or_else(|| id.to_string(), |(_, name)| name.clone())
        };
        let role = project.role_of(agent).map(|(_, role)| role);
        NewConversation {
            context: Some(ProjectContext {
                path: project.path.clone(),
                text: project.context_for(agent, &name),
            }),
            model: role.and_then(|role| role.model.clone()),
            effort: role.and_then(|role| role.effort.clone()),
        }
    }
}

impl AgentChooserDelegate {
    /// The first code library of which `from` may read more than `to`, among those of the
    /// project and those SpecWeave can search.
    fn wider_access(&self, from: &str, to: &str, cx: &App) -> Option<String> {
        let mut libraries: Vec<String> = RefsStore::try_global(cx)
            .map(|store| {
                store
                    .read(cx)
                    .searchable()
                    .into_iter()
                    .map(|(name, _)| name)
                    .collect()
            })
            .unwrap_or_default();
        if let Some(listed) = self
            .project_file
            .as_ref()
            .and_then(|project| project.libraries.as_ref())
        {
            libraries.extend(listed.iter().cloned());
        }
        wider_code_access(self.project_file.as_ref(), from, to, &libraries).map(str::to_string)
    }
}

impl PickerDelegate for AgentChooserDelegate {
    type ListItem = ListItem;

    fn name() -> &'static str {
        "agent chooser"
    }

    fn placeholder_text(&self, _window: &mut Window, _cx: &mut App) -> Arc<str> {
        match self.purpose {
            Purpose::Send { .. } => "Send to…".into(),
            Purpose::NewConversation => "New conversation with…".into(),
        }
    }

    fn match_count(&self) -> usize {
        self.choices.len()
    }

    fn selected_index(&self) -> usize {
        self.selected_index
    }

    fn set_selected_index(&mut self, ix: usize, _: &mut Window, _: &mut Context<Picker<Self>>) {
        self.selected_index = ix;
    }

    fn update_matches(
        &mut self,
        _query: String,
        _window: &mut Window,
        _cx: &mut Context<Picker<Self>>,
    ) -> Task<()> {
        Task::ready(())
    }

    fn confirm(&mut self, _: bool, window: &mut Window, cx: &mut Context<Picker<Self>>) {
        if let Some(choice) = self.choices.get(self.selected_index) {
            let agent = choice.id.clone();
            if let Purpose::Send {
                from: Some(from), ..
            } = &self.purpose
                && let Some(library) = self.wider_access(from, &agent.0, cx)
            {
                let message = format!(
                    "This response may hold code of `{library}` that {} may not read: pass it a reviewed specification instead.",
                    choice.name
                );
                self.workspace
                    .update(cx, |workspace, cx| notify(workspace, &message, cx))
                    .ok();
                self.dismissed(window, cx);
                return;
            }
            let new_conversation = self.new_conversation(&agent.0);
            let purpose = self.purpose.clone();
            let workspace = self.workspace.clone();
            // The agent panel is used once the chooser is closed and nothing else is being
            // updated: the message editor reads the workspace.
            window.defer(cx, move |window, cx| {
                let Some(panel) = workspace
                    .update(cx, |workspace, cx| {
                        workspace.focus_panel::<AgentPanel>(window, cx);
                        workspace.panel::<AgentPanel>(cx)
                    })
                    .ok()
                    .flatten()
                else {
                    log::warn!("the agent panel is not available");
                    return;
                };
                panel.update(cx, |panel, cx| match purpose {
                    Purpose::Send { text, .. } => {
                        panel.send_text_to_agent(agent, text, new_conversation, window, cx)
                    }
                    Purpose::NewConversation => {
                        panel.start_conversation_with_agent(agent, new_conversation, window, cx)
                    }
                });
            });
        }
        self.dismissed(window, cx);
    }

    fn dismissed(&mut self, _: &mut Window, cx: &mut Context<Picker<Self>>) {
        self.chooser.update(cx, |_, cx| cx.emit(DismissEvent)).ok();
    }

    fn render_match(
        &self,
        ix: usize,
        selected: bool,
        _: &mut Window,
        _: &mut Context<Picker<Self>>,
    ) -> Option<Self::ListItem> {
        let choice = self.choices.get(ix)?;
        let mut item = ListItem::new(ix)
            .inset(true)
            .spacing(ListItemSpacing::Sparse)
            .toggle_state(selected)
            .child(Label::new(choice.name.clone()));
        if let Some(role) = &choice.role {
            item = item.end_slot(Label::new(role.clone()).color(Color::Muted));
        }
        Some(item)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_reader_names_the_action_that_offers_text_to_an_agent() {
        assert_eq!(
            <SendResponseToAgent as gpui::Action>::name_for_type(),
            specweave_docs_ui::SEND_TO_AGENT_ACTION
        );
    }
}
