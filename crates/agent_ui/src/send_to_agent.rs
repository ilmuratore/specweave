//! SpecWeave: sends text to the conversation of a chosen agent, so that the maintainer passes
//! messages between agents without copying them from one window to another.

use std::path::PathBuf;

use acp_thread::MentionUri;
use agent_client_protocol::v2::schema as acp_v2;
use gpui::{Action, Context, Entity, WeakEntity, Window};
use project::AgentId;
use schemars::JsonSchema;
use serde::Deserialize;
use workspace::{Toast, Workspace, notifications::NotificationId};

use crate::{
    Agent, AgentInitialContent, AgentPanel, AgentThreadSource, ConversationView,
    conversation_view::ThreadView, thread_metadata_store::ThreadMetadataStore,
};

/// Sends the text of an agent's response to another agent, which SpecWeave asks for. The
/// button under each response dispatches it.
#[derive(Clone, PartialEq, Deserialize, JsonSchema, Action)]
#[action(namespace = project)]
#[serde(deny_unknown_fields)]
pub struct SendResponseToAgent {
    /// The text of the response.
    #[serde(default)]
    pub text: String,
    /// The id of the agent that wrote the response, so that SpecWeave can refuse to pass code it
    /// read to an agent that may not read it.
    #[serde(default)]
    pub from_agent: Option<String>,
}

/// What a conversation started by [`AgentPanel::send_text_to_agent`] begins with.
#[derive(Default)]
pub struct NewConversation {
    /// The context of the project for this agent, attached to the first message.
    pub context: Option<ProjectContext>,
    /// The model to choose, among those the agent offers.
    pub model: Option<String>,
    /// The reasoning level to choose, among those the agent offers.
    pub effort: Option<String>,
}

pub struct ProjectContext {
    /// The file the context comes from, shown as the attachment.
    pub path: PathBuf,
    pub text: String,
}

impl AgentPanel {
    /// Writes `text` in the message editor of the latest conversation of `agent_id` in this
    /// project, resumed if it is closed, without sending it. Without one, starts a
    /// conversation with the project context attached before `text`, and chooses the model and
    /// reasoning level of `new_conversation` once the agent is ready.
    pub fn send_text_to_agent(
        &mut self,
        agent_id: AgentId,
        text: String,
        new_conversation: NewConversation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let project = self.project.read(cx);
        let paths = project.worktree_paths(cx);
        let remote = project.remote_connection_options(cx).cloned();
        let latest = ThreadMetadataStore::try_global(cx).and_then(|store| {
            store
                .read(cx)
                .entries_for_path(paths.folder_path_list(), remote.as_ref())
                .filter(|thread| thread.agent_id == agent_id)
                .max_by_key(|thread| thread.interacted_at.unwrap_or(thread.updated_at))
                .map(|thread| thread.thread_id)
        });
        let agent = Agent::Custom { id: agent_id };

        if let Some(thread_id) = latest {
            self.load_agent_thread(
                agent,
                thread_id,
                None,
                None,
                true,
                AgentThreadSource::AgentPanel,
                window,
                cx,
            );
            if let Some(view) = self.active_conversation_view().cloned() {
                when_ready(&view, window, cx, move |thread, window, cx| {
                    thread.active_editor(cx).update(cx, |editor, cx| {
                        editor.append_message(
                            vec![acp_v2::ContentBlock::Text(acp_v2::TextContent::new(text))],
                            Some("\n\n"),
                            window,
                            cx,
                        );
                    });
                });
            }
            return;
        }

        self.start_with(agent, new_conversation, Some(text), window, cx);
    }

    /// Starts a new conversation with `agent_id`, with the project context attached, and
    /// chooses the model and reasoning level of `new_conversation` once the agent is ready.
    pub fn start_conversation_with_agent(
        &mut self,
        agent_id: AgentId,
        new_conversation: NewConversation,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let agent = Agent::Custom { id: agent_id };
        self.start_with(agent, new_conversation, None, window, cx);
    }

    fn start_with(
        &mut self,
        agent: Agent,
        new_conversation: NewConversation,
        text: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let NewConversation {
            context,
            model,
            effort,
        } = new_conversation;
        let mut blocks = Vec::new();
        if let Some(context) = context {
            let uri = MentionUri::File {
                abs_path: context.path,
            }
            .to_uri()
            .to_string();
            blocks.push(acp_v2::ContentBlock::Resource(
                acp_v2::EmbeddedResource::new(
                    acp_v2::EmbeddedResourceResource::TextResourceContents(
                        acp_v2::TextResourceContents::new(context.text, uri),
                    ),
                ),
            ));
            blocks.push(acp_v2::ContentBlock::Text(acp_v2::TextContent::new("\n\n")));
        }
        if let Some(text) = text {
            blocks.push(acp_v2::ContentBlock::Text(acp_v2::TextContent::new(text)));
        }
        self.external_thread(
            Some(agent),
            None,
            None,
            None,
            Some(AgentInitialContent::ContentBlock {
                blocks,
                auto_submit: false,
            }),
            true,
            AgentThreadSource::AgentPanel,
            window,
            cx,
        );
        let wanted: Vec<(acp_v2::SessionConfigOptionCategory, String)> = [
            (acp_v2::SessionConfigOptionCategory::Model, model),
            (acp_v2::SessionConfigOptionCategory::ThoughtLevel, effort),
        ]
        .into_iter()
        .filter_map(|(category, value)| Some((category, value?)))
        .collect();
        if wanted.is_empty() {
            return;
        }
        let workspace = self.workspace.clone();
        if let Some(view) = self.active_conversation_view().cloned() {
            when_ready(&view, window, cx, move |thread, _, cx| {
                choose_options(thread, wanted, workspace, cx);
            });
        }
    }
}

/// Runs `run` on the thread of `view` as soon as it has one, and never within the caller's
/// update: a conversation being resumed or started has no thread until its agent answers.
fn when_ready(
    view: &Entity<ConversationView>,
    window: &mut Window,
    cx: &mut Context<AgentPanel>,
    run: impl FnOnce(&mut ThreadView, &mut Window, &mut Context<ThreadView>) + 'static,
) {
    let mut run = Some(run);
    let mut try_run =
        move |view: &Entity<ConversationView>, window: &mut Window, cx: &mut gpui::App| {
            let Some(thread) = view.read(cx).active_thread().cloned() else {
                return;
            };
            if let Some(run) = run.take() {
                thread.update(cx, |thread, cx| run(thread, window, cx));
            }
        };
    if view.read(cx).active_thread().is_some() {
        // Deferred: callers such as workspace actions are updating the workspace, which the
        // message editor reads.
        let view = view.clone();
        cx.defer_in(window, move |_, window, cx| try_run(&view, window, cx));
        return;
    }
    // Once `run` has run the observer does nothing; it goes with the conversation.
    cx.observe_in(view, window, move |_, view, window, cx| {
        try_run(&view, window, cx);
    })
    .detach();
}

/// Chooses each wanted value among those the agent offers for its category, and tells the
/// maintainer about any that cannot be chosen.
fn choose_options(
    thread: &mut ThreadView,
    wanted: Vec<(acp_v2::SessionConfigOptionCategory, String)>,
    workspace: WeakEntity<Workspace>,
    cx: &mut Context<ThreadView>,
) {
    let acp_thread = thread.thread.read(cx);
    let connection = acp_thread.connection().clone();
    let session_id = acp_thread.session_id().clone();
    let problems: Vec<String> = match connection.session_config_options(&session_id, cx) {
        None => vec![
            "This agent does not let SpecWeave choose its model or reasoning level: choose them from its menu."
                .to_string(),
        ],
        Some(options) if options.is_read_only() => {
            vec!["This agent does not let its model or reasoning level be changed.".to_string()]
        }
        Some(options) => {
            let offered = options.config_options();
            let mut problems = Vec::new();
            for (category, value) in wanted {
                match choose_value(&offered, &category, &value) {
                    Ok((config_id, value_id)) => {
                        let workspace = workspace.clone();
                        let response = options.set_config_option(
                            config_id,
                            acp_v2::SessionConfigOptionValue::id(value_id),
                            cx,
                        );
                        cx.spawn(async move |_, cx| {
                            if let Err(error) = response.await {
                                cx.update(|cx| notify(&workspace, format!("Could not choose {value}: {error:#}"), cx));
                            }
                        })
                        .detach();
                    }
                    Err(problem) => problems.push(problem),
                }
            }
            problems
        }
    };
    if !problems.is_empty() {
        notify(&workspace, problems.join(" "), cx);
    }
}

fn notify(workspace: &WeakEntity<Workspace>, message: String, cx: &mut gpui::App) {
    log::warn!("{message}");
    workspace
        .update(cx, |workspace, cx| {
            workspace.show_toast(
                Toast::new(NotificationId::unique::<NewConversation>(), message),
                cx,
            );
        })
        .ok();
}

/// The option of `category` and its value matching `wanted`, compared without case, spaces or
/// punctuation against the value id and its label; otherwise the values offered.
fn choose_value(
    options: &[acp_v2::SessionConfigOption],
    category: &acp_v2::SessionConfigOptionCategory,
    wanted: &str,
) -> Result<(acp_v2::SessionConfigId, acp_v2::SessionConfigValueId), String> {
    let kind = match category {
        acp_v2::SessionConfigOptionCategory::Model => "model",
        _ => "reasoning level",
    };
    let Some((config_id, select)) =
        options
            .iter()
            .find_map(|option| match (&option.kind, option.category.as_ref()) {
                (acp_v2::SessionConfigKind::Select(select), Some(found)) if found == category => {
                    Some((option.config_id.clone(), select))
                }
                _ => None,
            })
    else {
        return Err(format!("This agent offers no {kind} to choose."));
    };
    let values: Vec<&acp_v2::SessionConfigSelectOption> = match &select.options {
        acp_v2::SessionConfigSelectOptions::Ungrouped(values) => values.iter().collect(),
        acp_v2::SessionConfigSelectOptions::Grouped(groups) => groups
            .iter()
            .flat_map(|group| group.options.iter())
            .collect(),
        _ => Vec::new(),
    };
    let key = |text: &str| -> String {
        text.chars()
            .filter(char::is_ascii_alphanumeric)
            .flat_map(char::to_lowercase)
            .collect()
    };
    let wanted_key = key(wanted);
    if let Some(value) = values
        .iter()
        .find(|value| key(&value.value.0) == wanted_key || key(&value.name) == wanted_key)
    {
        return Ok((config_id, value.value.clone()));
    }
    let names: Vec<&str> = values.iter().map(|value| value.name.as_str()).collect();
    Err(format!(
        "The {kind} “{wanted}” is not offered; the agent offers: {}.",
        names.join(", ")
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(
        config_id: &str,
        category: acp_v2::SessionConfigOptionCategory,
        values: &[(&str, &str)],
    ) -> acp_v2::SessionConfigOption {
        acp_v2::SessionConfigOption::select(
            config_id,
            config_id,
            values[0].0,
            values
                .iter()
                .map(|(value, name)| acp_v2::SessionConfigSelectOption::new(*value, *name))
                .collect::<Vec<_>>(),
        )
        .category(category)
    }

    #[test]
    fn values_are_chosen_by_id_or_label_of_their_category() {
        use acp_v2::SessionConfigOptionCategory::*;
        let options = vec![
            option(
                "model",
                Model,
                &[("gpt-6-luna", "6 Luna"), ("gpt-6.2-sol", "6.2 Sol")],
            ),
            option(
                "effort",
                ThoughtLevel,
                &[("medium", "Medium"), ("high", "High")],
            ),
        ];
        let chosen = choose_value(&options, &Model, "6.2-sol").expect("model");
        assert_eq!(
            (chosen.0.0.as_ref(), chosen.1.0.as_ref()),
            ("model", "gpt-6.2-sol")
        );
        let chosen = choose_value(&options, &ThoughtLevel, "HIGH").expect("effort");
        assert_eq!(chosen.1.0.as_ref(), "high");
        assert_eq!(
            choose_value(&options, &Model, "opus-5.5").expect_err("missing"),
            "The model “opus-5.5” is not offered; the agent offers: 6 Luna, 6.2 Sol."
        );
        assert_eq!(
            choose_value(&options[..1], &ThoughtLevel, "high").expect_err("no option"),
            "This agent offers no reasoning level to choose."
        );
    }
}
