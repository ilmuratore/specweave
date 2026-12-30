use std::{sync::Arc, time::Duration};

use editor::{Editor, EditorEvent};
use fs::Fs;
use gpui::{
    Action, App, AsyncWindowContext, ClipboardItem, Context, Entity, EventEmitter, FocusHandle,
    Focusable, Pixels, Render, SharedString, Subscription, Task, WeakEntity, Window,
};
use settings::Settings as _;
use specweave_docs::{
    HIGHLIGHT_END, HIGHLIGHT_START, SearchHit, SearchQuery, SourceKind, refs::LicenseClass,
};
use specweave_project::CodeAccess;
use ui::{
    Button, ContextMenu, DropdownMenu, HighlightedLabel, IconButton, IconName, Label, LabelSize,
    Tooltip, prelude::*,
};
use util::ResultExt as _;
use workspace::{
    Workspace,
    dock::{DockPosition, Panel, PanelEvent},
};

use crate::{
    AddCodeLibrary, CancelIndexing, DocsSettings, DocsStore, IndexingState, RefsHit, RefsState,
    RefsStore, Reindex, SetLibrary, ToggleFocus, reader,
};

const SEARCH_DEBOUNCE: Duration = Duration::from_millis(150);
const RESULT_LIMIT: usize = 50;
const CODE_RESULT_LIMIT: usize = 20;

pub struct DocsPanel {
    workspace: WeakEntity<Workspace>,
    fs: Arc<dyn Fs>,
    focus_handle: FocusHandle,
    query_editor: Entity<Editor>,
    store: Entity<DocsStore>,
    refs: Entity<RefsStore>,
    filters: Filters,
    results: Vec<SearchHit>,
    /// Pieces of the code libraries, permissive code only: see [`DocsPanel::code_access`].
    code_results: Vec<RefsHit>,
    search_error: Option<SharedString>,
    show_problems: bool,
    show_refs_problems: bool,
    search: Task<()>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Filter {
    Vendor,
    Set,
    Kind,
    Relevance,
}

impl Filter {
    const ALL: [Filter; 4] = [Filter::Vendor, Filter::Set, Filter::Kind, Filter::Relevance];

    fn name(self) -> &'static str {
        match self {
            Filter::Vendor => "Vendor",
            Filter::Set => "Set",
            Filter::Kind => "Kind",
            Filter::Relevance => "Relevance",
        }
    }
}

#[derive(Default)]
struct Filters {
    vendor: Option<String>,
    set: Option<String>,
    kind: Option<String>,
    relevance: Option<String>,
}

impl Filters {
    fn get(&self, filter: Filter) -> &Option<String> {
        match filter {
            Filter::Vendor => &self.vendor,
            Filter::Set => &self.set,
            Filter::Kind => &self.kind,
            Filter::Relevance => &self.relevance,
        }
    }

    fn get_mut(&mut self, filter: Filter) -> &mut Option<String> {
        match filter {
            Filter::Vendor => &mut self.vendor,
            Filter::Set => &mut self.set,
            Filter::Kind => &mut self.kind,
            Filter::Relevance => &mut self.relevance,
        }
    }
}

impl DocsPanel {
    pub fn load(
        workspace: WeakEntity<Workspace>,
        cx: AsyncWindowContext,
    ) -> Task<anyhow::Result<Entity<Self>>> {
        cx.spawn(async move |cx| {
            workspace.update_in(cx, |workspace, window, cx| {
                let fs = workspace.app_state().fs.clone();
                let workspace = cx.weak_entity();
                cx.new(|cx| Self::new(workspace, fs, window, cx))
            })
        })
    }

    fn new(
        workspace: WeakEntity<Workspace>,
        fs: Arc<dyn Fs>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query_editor = cx.new(|cx| {
            let mut editor = Editor::single_line(window, cx);
            editor.set_placeholder_text("Search the documentation…", window, cx);
            editor
        });
        let store = DocsStore::global(cx);
        let refs = RefsStore::global(cx);
        let subscriptions = vec![
            cx.observe(&refs, |_, _, cx| cx.notify()),
            cx.subscribe_in(&query_editor, window, |panel, _, event, _, cx| {
                if let EditorEvent::BufferEdited = event {
                    panel.schedule_search(cx);
                }
            }),
            cx.observe(&store, |panel, _, cx| {
                panel.schedule_search(cx);
                cx.notify();
            }),
        ];
        Self {
            workspace,
            fs,
            focus_handle: cx.focus_handle(),
            query_editor,
            store,
            refs,
            filters: Filters::default(),
            results: Vec::new(),
            code_results: Vec::new(),
            search_error: None,
            show_problems: false,
            show_refs_problems: false,
            search: Task::ready(()),
            _subscriptions: subscriptions,
        }
    }

    fn schedule_search(&mut self, cx: &mut Context<Self>) {
        let query = SearchQuery {
            text: self.query_editor.read(cx).text(cx),
            vendor: self.filters.vendor.clone(),
            set: self.filters.set.clone(),
            document_kind: self.filters.kind.clone(),
            relevance: self.filters.relevance.clone(),
            limit: RESULT_LIMIT,
        };
        if query.text.trim().is_empty() {
            self.results.clear();
            self.code_results.clear();
            self.search_error = None;
            self.search = Task::ready(());
            cx.notify();
            return;
        }
        self.search = cx.spawn(async move |panel, cx| {
            cx.background_executor().timer(SEARCH_DEBOUNCE).await;
            let Ok((search, code_search)) = panel.update(cx, |panel, cx| {
                let text = query.text.clone();
                let access = panel.code_access(cx);
                (
                    panel.store.read(cx).search(query, cx),
                    panel
                        .refs
                        .read(cx)
                        .search(&access, text, CODE_RESULT_LIMIT, cx),
                )
            }) else {
                return;
            };
            let result = search.await;
            // The code libraries are optional: without them, or when they fail, the documents
            // still show.
            let code = code_search.await.log_err().unwrap_or_default();
            panel
                .update(cx, |panel, cx| {
                    match result {
                        Ok(results) => {
                            panel.results = results;
                            panel.search_error = None;
                        }
                        Err(error) => panel.search_error = Some(format!("{error:#}").into()),
                    }
                    panel.code_results = code;
                    cx.notify();
                })
                .log_err();
        });
    }

    /// The code libraries the panel searches: only the permissive code, of the libraries that
    /// the project file lets an agent without a role read. The maintainer's editor is where code
    /// is written too, so copyleft code stays with the roles that read it (clean room).
    fn code_access(&self, cx: &App) -> Vec<(String, LicenseClass)> {
        let searchable = self.refs.read(cx).searchable();
        if searchable.is_empty() {
            return Vec::new();
        }
        let root = self.workspace.upgrade().and_then(|workspace| {
            workspace
                .read(cx)
                .project()
                .read(cx)
                .visible_worktrees(cx)
                .next()
                .map(|worktree| worktree.read(cx).abs_path().to_path_buf())
        });
        let project_file = match root.as_deref().map(specweave_project::Project::load) {
            None => None,
            Some(Ok(project_file)) => project_file,
            // An invalid project file gives no code library, as for the agents.
            Some(Err(_)) => return Vec::new(),
        };
        searchable
            .into_iter()
            .filter(|(name, _)| {
                specweave_project::code_access(project_file.as_ref(), "", name) != CodeAccess::None
            })
            .map(|(name, _)| (name, LicenseClass::Permissive))
            .collect()
    }

    /// Searches `text`, as `docs: look up` does with the word under the cursor.
    pub fn search_for(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.query_editor.update(cx, |editor, cx| {
            editor.set_text(text, window, cx);
        });
        self.schedule_search(cx);
    }

    fn open_code_hit(&mut self, hit: &RefsHit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        reader::open_at_row(
            workspace,
            hit.file.clone(),
            Some(hit.hit.start_line.saturating_sub(1)),
            window,
            cx,
        );
    }

    fn set_filter(&mut self, filter: Filter, value: Option<String>, cx: &mut Context<Self>) {
        *self.filters.get_mut(filter) = value;
        self.schedule_search(cx);
        cx.notify();
    }

    fn open_hit(&mut self, hit: &SearchHit, window: &mut Window, cx: &mut Context<Self>) {
        let Some(workspace) = self.workspace.upgrade() else {
            return;
        };
        match hit.kind {
            SourceKind::Pdf => {
                workspace.update(cx, |workspace, cx| {
                    reader::open(workspace, hit.key.clone(), hit.page, window, cx);
                });
            }
            SourceKind::Markdown => {
                let Some(path) = self.store.read(cx).source_path(&hit.key) else {
                    return;
                };
                reader::open_markdown(workspace, path, hit.section.clone(), window, cx);
            }
        }
    }

    fn render_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let store = self.store.read(cx);
        let mut lines = v_flex().gap_1();

        if store.library_root().is_none() {
            return lines
                .child(Label::new("No documentation library is configured.").color(Color::Muted))
                .child(
                    Button::new("choose-library", "Choose the documentation library…").on_click(
                        |_, window, cx| window.dispatch_action(SetLibrary.boxed_clone(), cx),
                    ),
                );
        }

        let status = store.status();
        let mut summary = format!("{} documents, {} pages", status.documents, status.pages);
        if let Some(mirror) = store.mirror() {
            summary.push_str(&format!(
                " · {} {} ({})",
                mirror.project,
                mirror.short_commit(),
                mirror.date.get(..10).unwrap_or(&mirror.date)
            ));
        }
        lines = lines.child(
            Label::new(summary)
                .size(LabelSize::Small)
                .color(Color::Muted),
        );

        match store.state() {
            IndexingState::Idle => {}
            IndexingState::Loading => {
                lines = lines.child(Label::new("Opening the library…").size(LabelSize::Small));
            }
            IndexingState::Indexing(progress) => {
                lines = lines.child(
                    h_flex()
                        .gap_1()
                        .child(
                            Label::new(format!(
                                "Indexing {}/{} · {}",
                                progress.done + 1,
                                progress.total,
                                progress.current
                            ))
                            .size(LabelSize::Small)
                            .truncate(),
                        )
                        .child(
                            IconButton::new("cancel-indexing", IconName::Close)
                                .tooltip(Tooltip::text("Stop indexing"))
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(CancelIndexing.boxed_clone(), cx)
                                }),
                        ),
                );
            }
            IndexingState::Embedding(progress) => {
                lines = lines.child(
                    h_flex()
                        .gap_1()
                        .child(
                            Label::new(format!(
                                "Preparing the search by meaning: {} of {} paragraphs",
                                progress.done, progress.total
                            ))
                            .size(LabelSize::Small)
                            .truncate(),
                        )
                        .child(
                            IconButton::new("cancel-embedding", IconName::Close)
                                .tooltip(Tooltip::text(
                                    "Stop; it goes on from here at the next indexing",
                                ))
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(CancelIndexing.boxed_clone(), cx)
                                }),
                        ),
                );
            }
        }

        if let Some(error) = store.engine_error() {
            lines = lines.child(
                Label::new(format!(
                    "PDFium is not available, PDFs cannot be indexed or shown: {error}"
                ))
                .size(LabelSize::Small)
                .color(Color::Warning),
            );
        }
        if let Some(error) = store.error() {
            lines = lines.child(
                Label::new(error.clone())
                    .size(LabelSize::Small)
                    .color(Color::Error),
            );
        }
        if store.last_report().is_some_and(|report| report.cancelled) {
            lines = lines.child(
                Label::new("Indexing was stopped; the index is partial.")
                    .size(LabelSize::Small)
                    .color(Color::Warning),
            );
        }

        let problems = status.problems.clone();
        if !problems.is_empty() {
            lines = lines.child(
                Button::new(
                    "toggle-problems",
                    format!("{} documents not indexed", problems.len()),
                )
                .label_size(LabelSize::Small)
                .color(Color::Warning)
                .on_click(cx.listener(|panel, _, _, cx| {
                    panel.show_problems = !panel.show_problems;
                    cx.notify();
                })),
            );
            if self.show_problems {
                lines = lines.children(problems.into_iter().map(|(key, problem)| {
                    Label::new(format!("{key}: {problem}"))
                        .size(LabelSize::Small)
                        .color(Color::Muted)
                }));
            }
        }

        lines.child(
            h_flex().child(
                Button::new("reindex", "Update index")
                    .label_size(LabelSize::Small)
                    .disabled(!matches!(store.state(), IndexingState::Idle))
                    .on_click(|_, window, cx| window.dispatch_action(Reindex.boxed_clone(), cx)),
            ),
        )
    }

    /// One line per code library: what its index holds, or why it is not searchable, with the
    /// entries that are not indexed on request.
    fn render_refs_status(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let refs = self.refs.read(cx);
        let mut lines = v_flex().gap_1();
        if refs.roots().is_empty() {
            return lines.child(
                Button::new("add-code-library", "Add a code library…")
                    .label_size(LabelSize::Small)
                    .on_click(|_, window, cx| {
                        window.dispatch_action(AddCodeLibrary.boxed_clone(), cx)
                    }),
            );
        }
        let mut problems = Vec::new();
        for library in refs.libraries() {
            let name = library
                .name
                .clone()
                .unwrap_or_else(|| library.root.to_string_lossy().into_owned());
            let (text, color) = match &library.error {
                Some(error) => (format!("Code · {name}: {error}"), Color::Error),
                None => (
                    format!(
                        "Code · {name}: {} entries, {} files",
                        library.status.entries, library.status.files
                    ),
                    Color::Muted,
                ),
            };
            lines = lines.child(Label::new(text).size(LabelSize::Small).color(color));
            problems.extend(
                library
                    .status
                    .problems
                    .iter()
                    .map(|(entry, problem)| format!("{name} · {entry}: {problem}")),
            );
        }
        if let RefsState::Indexing { library, progress } = refs.state() {
            lines = lines.child(
                Label::new(format!(
                    "Indexing code {library} {}/{} · {}",
                    progress.done + 1,
                    progress.total,
                    progress.current
                ))
                .size(LabelSize::Small)
                .truncate(),
            );
        }
        if !problems.is_empty() {
            lines = lines.child(
                Button::new(
                    "toggle-refs-problems",
                    format!("{} code entries not indexed", problems.len()),
                )
                .label_size(LabelSize::Small)
                .color(Color::Warning)
                .on_click(cx.listener(|panel, _, _, cx| {
                    panel.show_refs_problems = !panel.show_refs_problems;
                    cx.notify();
                })),
            );
            if self.show_refs_problems {
                lines = lines.children(problems.into_iter().map(|problem| {
                    Label::new(problem)
                        .size(LabelSize::Small)
                        .color(Color::Muted)
                }));
            }
        }
        lines
    }

    fn render_filters(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let facets = self.store.read(cx).facets().clone();
        let panel = cx.weak_entity();
        h_flex()
            .gap_1()
            .flex_wrap()
            .children(Filter::ALL.map(|filter| {
                let values = match filter {
                    Filter::Vendor => facets.vendors.clone(),
                    Filter::Set => facets.sets.clone(),
                    Filter::Kind => facets.document_kinds.clone(),
                    Filter::Relevance => facets.relevances.clone(),
                };
                let selected = self.filters.get(filter).clone();
                let label = selected
                    .clone()
                    .unwrap_or_else(|| filter.name().to_string());
                let panel = panel.clone();
                DropdownMenu::new(
                    filter.name(),
                    label,
                    ContextMenu::build(window, cx, move |mut menu, _, _| {
                        menu = menu.toggleable_entry(
                            format!("Any {}", filter.name().to_lowercase()),
                            selected.is_none(),
                            IconPosition::End,
                            None,
                            {
                                let panel = panel.clone();
                                move |_, cx| {
                                    panel
                                        .update(cx, |panel, cx| panel.set_filter(filter, None, cx))
                                        .ok();
                                }
                            },
                        );
                        for value in values {
                            let is_selected = selected.as_deref() == Some(value.as_str());
                            let panel = panel.clone();
                            menu = menu.toggleable_entry(
                                value.clone(),
                                is_selected,
                                IconPosition::End,
                                None,
                                move |_, cx| {
                                    panel
                                        .update(cx, |panel, cx| {
                                            panel.set_filter(filter, Some(value.clone()), cx)
                                        })
                                        .ok();
                                },
                            );
                        }
                        menu
                    }),
                )
                .trigger_size(ButtonSize::Compact)
            }))
    }

    fn render_results(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let mut list = v_flex()
            .id("docs-results")
            .flex_1()
            .overflow_y_scroll()
            .gap_2();
        if let Some(error) = &self.search_error {
            list = list.child(Label::new(error.clone()).color(Color::Error));
        } else if self.results.is_empty()
            && self.code_results.is_empty()
            && !self.query_editor.read(cx).is_empty(cx)
        {
            list = list.child(Label::new("No results").color(Color::Muted));
        }
        let code = self.render_code_results(cx);
        list.children(self.results.iter().enumerate().map(|(index, hit)| {
            let (snippet, highlights) = highlighted_snippet(&hit.snippet);
            let location = match (&hit.kind, &hit.section) {
                (SourceKind::Pdf, Some(section)) => format!("p. {} · {section}", hit.page),
                (SourceKind::Pdf, None) => format!("p. {}", hit.page),
                (SourceKind::Markdown, Some(section)) => section.clone(),
                (SourceKind::Markdown, None) => String::new(),
            };
            let citation = hit.citation();
            let open_hit = hit.clone();
            v_flex()
                .id(("docs-result", index))
                .p_1()
                .rounded_sm()
                .cursor_pointer()
                .hover(|style| style.bg(cx.theme().colors().element_hover))
                .on_click(cx.listener(move |panel, _, window, cx| {
                    panel.open_hit(&open_hit, window, cx);
                }))
                .child(
                    h_flex()
                        .justify_between()
                        .gap_1()
                        .child(
                            Label::new(match hit.kind {
                                // A mirrored document's revision already names its project.
                                SourceKind::Markdown => format!("{} · {}", hit.title, hit.revision),
                                SourceKind::Pdf => format!("{} · rev. {}", hit.title, hit.revision),
                            })
                            .size(LabelSize::Small)
                            .truncate(),
                        )
                        .child(
                            IconButton::new(("copy-citation", index), IconName::Copy)
                                .icon_size(IconSize::Small)
                                .tooltip(Tooltip::text("Copy citation"))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    cx.write_to_clipboard(ClipboardItem::new_string(
                                        citation.clone(),
                                    ));
                                }),
                        ),
                )
                .child(
                    Label::new(location)
                        .size(LabelSize::XSmall)
                        .color(Color::Muted)
                        .truncate(),
                )
                .child(
                    HighlightedLabel::new(snippet, highlights)
                        .size(LabelSize::Small)
                        .color(Color::Muted),
                )
        }))
        .children(code)
    }

    /// The pieces of reference code found, after the documents, each opening its file at its
    /// first line.
    fn render_code_results(&self, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        if self.code_results.is_empty() {
            return None;
        }
        let items: Vec<_> = self
            .code_results
            .iter()
            .enumerate()
            .map(|(index, found)| {
                let hit = &found.hit;
                let (snippet, highlights) = highlighted_snippet(&hit.snippet);
                let title = match &hit.name {
                    Some(name) => format!("{} {name}", hit.kind),
                    None => format!("lines {}–{}", hit.start_line, hit.end_line),
                };
                let citation = hit.citation();
                let open = found.clone();
                v_flex()
                    .id(("code-result", index))
                    .p_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(cx.theme().colors().element_hover))
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        panel.open_code_hit(&open, window, cx);
                    }))
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_1()
                            .child(Label::new(title).size(LabelSize::Small).truncate())
                            .child(
                                IconButton::new(("copy-code-citation", index), IconName::Copy)
                                    .icon_size(IconSize::Small)
                                    .tooltip(Tooltip::text("Copy citation"))
                                    .on_click(move |_, _, cx| {
                                        cx.stop_propagation();
                                        cx.write_to_clipboard(ClipboardItem::new_string(
                                            citation.clone(),
                                        ));
                                    }),
                            ),
                    )
                    .child(
                        Label::new(format!("{} · {}:{}", hit.entry, hit.path, hit.start_line))
                            .size(LabelSize::XSmall)
                            .color(Color::Muted)
                            .truncate(),
                    )
                    .child(
                        HighlightedLabel::new(snippet, highlights)
                            .size(LabelSize::Small)
                            .color(Color::Muted),
                    )
            })
            .collect();
        Some(
            v_flex()
                .gap_2()
                .child(
                    Label::new("Reference code, permissive only")
                        .size(LabelSize::Small)
                        .color(Color::Muted),
                )
                .children(items),
        )
    }
}

/// Removes the highlight markers of an FTS5 snippet and returns the byte positions of every
/// highlighted character.
fn highlighted_snippet(snippet: &str) -> (String, Vec<usize>) {
    let mut text = String::with_capacity(snippet.len());
    let mut highlights = Vec::new();
    let mut highlighted = false;
    for character in snippet.chars() {
        match character {
            HIGHLIGHT_START => highlighted = true,
            HIGHLIGHT_END => highlighted = false,
            '\n' | '\r' | '\t' => text.push(' '),
            character => {
                if highlighted {
                    highlights.push(text.len());
                }
                text.push(character);
            }
        }
    }
    (text, highlights)
}

impl EventEmitter<PanelEvent> for DocsPanel {}

impl Focusable for DocsPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for DocsPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .key_context("DocsPanel")
            .track_focus(&self.focus_handle)
            .size_full()
            .p_2()
            .gap_2()
            .child(self.render_status(cx))
            .child(self.render_refs_status(cx))
            .child(
                div()
                    .px_1()
                    .py_0p5()
                    .border_1()
                    .rounded_sm()
                    .border_color(cx.theme().colors().border)
                    .child(self.query_editor.clone()),
            )
            .child(self.render_filters(window, cx))
            .child(self.render_results(cx))
    }
}

impl Panel for DocsPanel {
    fn persistent_name() -> &'static str {
        "DocsPanel"
    }

    fn panel_key() -> &'static str {
        "DocsPanel"
    }

    fn activation_focus_handle(&self, cx: &App) -> FocusHandle {
        self.query_editor.focus_handle(cx)
    }

    fn position(&self, _window: &Window, cx: &App) -> DockPosition {
        DocsSettings::get_global(cx).dock
    }

    fn position_is_valid(&self, _position: DockPosition) -> bool {
        true
    }

    fn set_position(
        &mut self,
        position: DockPosition,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        settings::update_settings_file(self.fs.clone(), cx, move |settings, _| {
            settings
                .specweave
                .get_or_insert_default()
                .docs
                .get_or_insert_default()
                .dock = Some(position.into());
        });
    }

    fn default_size(&self, _window: &Window, cx: &App) -> Pixels {
        DocsSettings::get_global(cx).default_width
    }

    fn icon(&self, _window: &Window, cx: &App) -> Option<IconName> {
        DocsSettings::get_global(cx)
            .button
            .then_some(IconName::Book)
    }

    fn icon_tooltip(&self, _window: &Window, _cx: &App) -> Option<&'static str> {
        Some("Documentation")
    }

    fn toggle_action(&self) -> Box<dyn Action> {
        Box::new(ToggleFocus)
    }

    fn activation_priority(&self) -> u32 {
        8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippet_markers_become_highlight_positions() {
        let (text, highlights) = highlighted_snippet("a \u{2}bé\u{3}\nc");
        assert_eq!(text, "a bé c");
        assert_eq!(highlights, vec![2, 3]);
    }
}
