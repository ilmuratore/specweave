//! The documentation panel and PDF reader of SpecWeave, on top of `specweave_docs`.

mod models;
mod panel;
mod reader;
mod refs_store;
mod store;

use std::path::PathBuf;

use gpui::{App, ClipboardItem, Pixels, actions};
use settings::{IntoGpui as _, RegisterSetting, Settings};
use workspace::{Workspace, dock::DockPosition};

pub use panel::DocsPanel;
pub use reader::{DocsReader, SEND_TO_AGENT_ACTION};
pub use refs_store::{RefsHit, RefsLibrary, RefsState, RefsStore, code_index_file};
pub use store::{DocsStore, IndexingState};

actions!(
    docs,
    [
        /// Toggles focus on the documentation panel.
        ToggleFocus,
        /// Updates the indexes of the documentation library and of the code libraries.
        Reindex,
        /// Stops the update of the indexes.
        CancelIndexing,
        /// Chooses the folder of the documentation library.
        SetLibrary,
        /// Adds the folder of a code reference library.
        AddCodeLibrary,
        /// Searches the documentation and the code libraries for the selection, or the word under
        /// the cursor, of the active editor.
        LookUp,
        /// Copies the citation of the page shown in the PDF reader.
        CopyCitation,
        /// Copies the instructions on using the documentation library, to give to an agent.
        CopyAgentPrompt,
        /// Downloads the local models of docs_extract: llama.cpp and the Qwen3 reranker.
        DownloadModels,
        /// Shows the next page in the PDF reader.
        NextPage,
        /// Shows the previous page in the PDF reader.
        PreviousPage,
        /// Enlarges the page in the PDF reader.
        ZoomIn,
        /// Reduces the page in the PDF reader.
        ZoomOut,
    ]
);

#[derive(Clone, Debug, RegisterSetting)]
pub struct DocsSettings {
    pub library: Option<PathBuf>,
    pub code_libraries: Vec<PathBuf>,
    pub button: bool,
    pub dock: DockPosition,
    pub default_width: Pixels,
}

impl Settings for DocsSettings {
    fn from_settings(content: &settings::SettingsContent) -> Self {
        let docs = content
            .specweave
            .as_ref()
            .and_then(|specweave| specweave.docs.as_ref())
            .expect("default settings define specweave.docs");
        Self {
            library: docs
                .library
                .as_deref()
                .map(str::trim)
                .filter(|library| !library.is_empty())
                .map(PathBuf::from),
            code_libraries: docs
                .code_libraries
                .iter()
                .flatten()
                .map(|library| library.trim())
                .filter(|library| !library.is_empty())
                .map(PathBuf::from)
                .collect(),
            button: docs
                .button
                .expect("default settings define specweave.docs.button"),
            dock: docs
                .dock
                .expect("default settings define specweave.docs.dock")
                .into(),
            default_width: docs
                .default_width
                .expect("default settings define specweave.docs.default_width")
                .into_gpui(),
        }
    }
}

/// The selection of the active editor, or the word under its cursor, on one line.
fn word_to_look_up(workspace: &Workspace, cx: &App) -> Option<String> {
    let editor = workspace.active_item_as::<editor::Editor>(cx)?;
    let editor = editor.read(cx);
    let snapshot = editor.buffer().read(cx).snapshot(cx);
    let selection = editor.selections.newest_anchor();
    let text: String = if selection.start == selection.end {
        let (range, _) = snapshot.surrounding_word(selection.head(), None);
        snapshot.text_for_range(range).collect()
    } else {
        snapshot
            .text_for_range(selection.start..selection.end)
            .collect()
    };
    let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then_some(text)
}

pub fn init(cx: &mut App) {
    store::init(cx);
    refs_store::init(paths::data_dir().join("docs"), cx);
    reader::init(cx);
    cx.observe_new(|workspace: &mut Workspace, _, _| {
        workspace
            .register_action(|workspace, _: &ToggleFocus, window, cx| {
                workspace.toggle_panel_focus::<DocsPanel>(window, cx);
            })
            .register_action(|_, _: &Reindex, _, cx| {
                DocsStore::global(cx).update(cx, |store, cx| store.reindex(cx));
                RefsStore::global(cx).update(cx, |store, cx| store.reindex(cx));
            })
            .register_action(|_, _: &CancelIndexing, _, cx| {
                DocsStore::global(cx).update(cx, |store, _| store.cancel());
                RefsStore::global(cx).update(cx, |store, _| store.cancel());
            })
            .register_action(|workspace, _: &SetLibrary, _, cx| {
                store::choose_library(workspace.app_state().fs.clone(), cx);
            })
            .register_action(|workspace, _: &AddCodeLibrary, _, cx| {
                refs_store::add_code_library(workspace.app_state().fs.clone(), cx);
            })
            .register_action(|workspace, _: &LookUp, window, cx| {
                let Some(text) = word_to_look_up(workspace, cx) else {
                    return;
                };
                workspace.focus_panel::<DocsPanel>(window, cx);
                if let Some(panel) = workspace.panel::<DocsPanel>(cx) {
                    panel.update(cx, |panel, cx| panel.search_for(&text, window, cx));
                }
            })
            .register_action(|workspace, _: &DownloadModels, _, cx| {
                models::download_models(workspace, cx);
            })
            .register_action(|_, _: &CopyAgentPrompt, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(
                    specweave_docs::tools::AGENT_PROMPT.to_string(),
                ));
            });
    })
    .detach();
}
