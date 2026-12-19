use eframe::egui;
use egui_dock::{DockArea, DockState, TabViewer};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    fs::OpenOptions,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::Duration,
};
use studio_app::{
    ApplicationOperationError, ArchiveInfo, CancellationToken, DEFAULT_MAX_TEXT_BYTES,
    DocumentMetadata, DocumentView, GitActionOperation, GitActionOperationEvent, GitActionRequest,
    GitActionResponse, IndexOperationReport, IndexProgress, InventorySummary, LibraryOperation,
    LibraryOperationEvent, LibraryOperationStatus, LibrarySnapshotRequest, ReaderOperation,
    ReaderOperationEvent, ReaderRequest, ReaderResponse, ScanConfig, SearchHit, SearchOperation,
    SearchOperationEvent, SearchOperationStatus, SearchRequest, StudioApplication,
    WorkspaceOperation, WorkspaceOperationEvent, WorkspaceOperationStatus,
    WorkspaceSnapshotRequest, WorkspaceStatus,
};
use studio_editor::{DEFAULT_MAX_EDITOR_BYTES, EditorDocument, LineEnding};
use studio_terminal::{
    ShellProfile, TerminalColor, TerminalManager, TerminalSessionId, TerminalSize, discover_shells,
};
use syntect::{
    easy::HighlightLines,
    highlighting::ThemeSet,
    parsing::{SyntaxDefinition, SyntaxSet},
    util::LinesWithEndings,
};
mod ai_panel;
mod archives_panel;
mod dashboard_panel;
mod editor_panel;
mod library_panel;
mod menu_bar;
mod navigation;
mod pdf_reader;
mod reader_panel;
mod search_panel;
mod settings_panel;
mod tasks_panel;
mod terminal_panel;
mod vc_panel;
mod workspace_tree;
use menu_bar::MenuAction;
use navigation::Pane;
use pdf_reader::{MAX_PAGE_WIDTH, PdfOutlineEntry, PdfRenderService, RenderEvent};
use studio_workspace::{GitRemoteAction, GitRemoteTask, GitTaskEvent};
use workspace_tree::{TreeAction, WorkspaceTree};

fn main() -> eframe::Result {
    let arguments: Vec<_> = std::env::args_os().skip(1).collect();
    if arguments.iter().any(|argument| argument == "--version") {
        println!("SpecWeave Studio {}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    if arguments
        .iter()
        .any(|argument| argument == "--help" || argument == "-h")
    {
        println!(
            "SpecWeave Studio {}\nA local-first document and engineering workspace.\n\nOptions:\n  -h, --help       Show help\n      --version    Show version",
            env!("CARGO_PKG_VERSION")
        );
        return Ok(());
    }
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("SpecWeave Studio")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 640.0]),
        ..Default::default()
    };
    eframe::run_native(
        "SpecWeave Studio",
        options,
        Box::new(|context| Ok(Box::new(StudioApp::new(context)))),
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorCommand {
    Find,
    Replace,
    GoToLine,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FindShortcutTarget {
    Editor,
    Global,
}

fn find_shortcut_target(editor_text_has_focus: bool) -> FindShortcutTarget {
    if editor_text_has_focus {
        FindShortcutTarget::Editor
    } else {
        FindShortcutTarget::Global
    }
}

fn pwsh_unavailable_message(shells: &[ShellProfile], english: bool) -> Option<&'static str> {
    (!shells
        .iter()
        .any(|shell| shell.name == "PowerShell 7 (pwsh)"))
    .then_some(if english {
        "PowerShell 7 (pwsh) was not found on PATH or in standard install directories."
    } else {
        "PowerShell 7 (pwsh) non è installato o non è presente nel PATH."
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum TerminalInputAction {
    Bytes(Vec<u8>),
    Interrupt,
    RejectedPaste,
}

fn terminal_input_actions(events: &[egui::Event]) -> Vec<TerminalInputAction> {
    let mut actions = Vec::new();
    for event in events {
        match event {
            egui::Event::Text(text) if !text.is_empty() => {
                actions.push(TerminalInputAction::Bytes(text.as_bytes().to_vec()));
            }
            egui::Event::Paste(text) => {
                if text.len() <= 64 * 1024 && !text.chars().any(|c| c.is_control()) {
                    actions.push(TerminalInputAction::Bytes(text.as_bytes().to_vec()));
                } else {
                    actions.push(TerminalInputAction::RejectedPaste);
                }
            }
            egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } => {
                if modifiers.ctrl && !modifiers.shift && *key == egui::Key::C {
                    actions.push(TerminalInputAction::Interrupt);
                    continue;
                }
                let bytes: &[u8] = match key {
                    egui::Key::Enter => b"\r",
                    egui::Key::Backspace => b"\x7f",
                    egui::Key::Tab if modifiers.shift => b"\x1b[Z",
                    egui::Key::Tab => b"\t",
                    egui::Key::Escape => b"\x1b",
                    egui::Key::ArrowUp => b"\x1b[A",
                    egui::Key::ArrowDown => b"\x1b[B",
                    egui::Key::ArrowRight => b"\x1b[C",
                    egui::Key::ArrowLeft => b"\x1b[D",
                    egui::Key::Home => b"\x1b[H",
                    egui::Key::End => b"\x1b[F",
                    egui::Key::Delete => b"\x1b[3~",
                    egui::Key::Insert if !modifiers.shift => b"\x1b[2~",
                    egui::Key::PageUp => b"\x1b[5~",
                    egui::Key::PageDown => b"\x1b[6~",
                    _ => &[],
                };
                if !bytes.is_empty() {
                    actions.push(TerminalInputAction::Bytes(bytes.to_vec()));
                }
            }
            _ => {}
        }
    }
    actions
}

fn terminal_session_accepts_input(status: Option<&str>) -> bool {
    status == Some("Running")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UserSettings {
    #[serde(default)]
    schema_version: u32,
    database_path: String,
    library_root: String,
    workspace_path: String,
    #[serde(default = "default_exclusion_text")]
    excluded_directories: String,
    #[serde(default = "default_exclusion_extensions")]
    excluded_extensions: String,
    #[serde(default = "default_max_text_bytes")]
    max_text_bytes: u64,
    #[serde(default)]
    dock_layout: Option<Vec<Pane>>,
    #[serde(default)]
    workspace_tree_expanded: Vec<String>,
    #[serde(default)]
    workspace_tree_selected: Option<String>,
    #[serde(default = "default_ui_scale")]
    ui_scale_percent: u16,
    #[serde(default = "default_font_size")]
    font_size: u16,
    #[serde(default = "default_editor_font_size")]
    editor_font_size: u16,
    #[serde(default = "default_reader_font_size")]
    reader_font_size: u16,
    #[serde(default)]
    high_contrast: bool,
    #[serde(default)]
    large_controls: bool,
    #[serde(default = "default_pdfium_path")]
    pdfium_path: String,
    #[serde(default = "default_pdf_zoom")]
    pdf_zoom: f32,
    #[serde(default)]
    pdf_last_pages: BTreeMap<String, u32>,
    #[serde(default)]
    dock_state: Option<serde_json::Value>,
    #[serde(default = "default_terminal_font_size")]
    terminal_font_size: u16,
    #[serde(default = "default_terminal_scrollback")]
    terminal_scrollback_rows: u32,
    #[serde(default)]
    ai_provider: studio_ai::ProviderConfig,
    /// Retains obsolete and future settings during ordinary saves without exposing removed features.
    #[serde(default)]
    #[serde(flatten)]
    preserved_settings: BTreeMap<String, serde_json::Value>,
}

fn default_ui_scale() -> u16 {
    100
}
fn default_font_size() -> u16 {
    16
}
fn default_editor_font_size() -> u16 {
    15
}
fn default_reader_font_size() -> u16 {
    17
}
fn default_pdf_zoom() -> f32 {
    1.0
}
fn default_terminal_font_size() -> u16 {
    14
}
fn default_terminal_scrollback() -> u32 {
    5000
}
const PDF_ZOOM_PRESETS: [u16; 8] = [50, 75, 100, 125, 150, 200, 300, 400];

fn pdf_render_width(logical_width: f32, pixels_per_point: f32) -> u16 {
    (logical_width * pixels_per_point.max(1.0))
        .round()
        .clamp(320.0, f32::from(MAX_PAGE_WIDTH)) as u16
}
fn default_pdfium_path() -> String {
    std::env::var_os("SPECWEAVE_PDFIUM")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| PathBuf::from("."))
                .join("resources/pdfium/pdfium.dll")
        })
        .to_string_lossy()
        .into_owned()
}

fn default_max_text_bytes() -> u64 {
    DEFAULT_MAX_TEXT_BYTES
}

fn default_exclusion_text() -> String {
    ".git,target,node_modules,.cache,dist,build,out,bin,obj,.vendor".into()
}
fn default_exclusion_extensions() -> String {
    "exe,dll,sys,so,dylib,obj,lib,pdb,class,jar,bin,elf,pe".into()
}

impl Default for UserSettings {
    fn default() -> Self {
        let root = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));
        Self {
            schema_version: 2,
            database_path: std::env::var("SPECWEAVE_DATABASE").unwrap_or_else(|_| {
                root.join("data/database/library.sqlite3")
                    .to_string_lossy()
                    .into_owned()
            }),
            library_root: std::env::var("SPECWEAVE_LIBRARY")
                .unwrap_or_else(|_| root.join("data/library").to_string_lossy().into_owned()),
            workspace_path: String::new(),
            excluded_directories: default_exclusion_text(),
            excluded_extensions: default_exclusion_extensions(),
            max_text_bytes: DEFAULT_MAX_TEXT_BYTES,
            dock_layout: None,
            workspace_tree_expanded: Vec::new(),
            workspace_tree_selected: None,
            ui_scale_percent: default_ui_scale(),
            font_size: default_font_size(),
            editor_font_size: default_editor_font_size(),
            reader_font_size: default_reader_font_size(),
            high_contrast: false,
            large_controls: false,
            pdfium_path: default_pdfium_path(),
            pdf_zoom: default_pdf_zoom(),
            pdf_last_pages: BTreeMap::new(),
            dock_state: None,
            terminal_font_size: default_terminal_font_size(),
            terminal_scrollback_rows: default_terminal_scrollback(),
            ai_provider: studio_ai::ProviderConfig::default(),
            preserved_settings: BTreeMap::new(),
        }
    }
}

struct ScanMessage {
    progress: Option<IndexProgress>,
    report: Option<Result<IndexOperationReport, String>>,
}

enum AiUiMessage {
    Status(String),
    Text(String),
    ReplaceText(String),
    Sources(Vec<SearchHit>),
    CitationDetails(Vec<studio_ai::ValidatedCitation>),
    PatchProposal(Result<studio_ai::PatchPlan, String>),
    EmbeddingDigest(Option<String>),
    ConversationTurn(String, String, String, String),
    Finished,
}

struct StudioApp {
    state: StudioState,
    dock: DockState<Pane>,
}

struct StudioState {
    english: bool,
    dark: bool,
    settings: UserSettings,
    workspace_path_draft: String,
    application: Option<StudioApplication>,
    database_summary: Option<InventorySummary>,
    database_error: Option<String>,
    library_documents: Vec<DocumentMetadata>,
    library_documents_error: Option<String>,
    library_archives: Vec<ArchiveInfo>,
    library_archives_error: Option<String>,
    library_snapshot_operations: Vec<LibraryOperation>,
    active_library_snapshot_operation: Option<u64>,
    library_snapshot_status: Option<LibraryOperationStatus>,
    reader_operations: Vec<ReaderOperation>,
    active_reader_operation: Option<u64>,
    reader_resolved_key: Option<(String, PathBuf)>,
    reader_resolved_document: Option<DocumentView>,
    reader_resolved_source_path: Option<PathBuf>,
    reader_resolved_error: Option<String>,
    reader_resolved_ready: bool,
    query: String,
    results: Vec<SearchHit>,
    selected: Option<SearchHit>,
    search_operations: Vec<SearchOperation>,
    active_search_operation: Option<u64>,
    search_status: Option<SearchOperationStatus>,
    search_error: Option<String>,
    workspace: Option<WorkspaceStatus>,
    workspace_error: Option<String>,
    scan_receiver: Option<Receiver<ScanMessage>>,
    scan_cancel: Option<CancellationToken>,
    scan_progress: Option<IndexProgress>,
    scan_report: Option<IndexOperationReport>,
    scan_error: Option<String>,
    settings_message: Option<String>,
    workspace_tree: WorkspaceTree,
    editor_documents: Vec<EditorDocument>,
    active_editor: Option<usize>,
    pending_close_editor: Option<usize>,
    editor_error: Option<String>,
    editor_find: String,
    editor_replace: String,
    editor_goto_line: String,
    editor_selection_query: String,
    goto_offset: Option<usize>,
    requested_pane: Option<Pane>,
    editor_position: Option<(usize, usize)>,
    open_file_dialog: bool,
    open_file_path: String,
    about_dialog: bool,
    editor_focus: Option<EditorCommand>,
    font_size_applied: u16,
    pdf_renderer: Option<PdfRenderService>,
    pdf_cache: VecDeque<PdfTexture>,
    pdf_request_id: u64,
    pdf_active_request: Option<u64>,
    pdf_pending_key: Option<PdfCacheKey>,
    pdf_outline: Vec<PdfOutlineEntry>,
    pdf_outline_key: Option<(PathBuf, String)>,
    pdf_outline_pending: Option<(u64, PathBuf, String)>,
    pdf_outline_error: Option<String>,
    pdf_outline_request_id: u64,
    pdf_page_aspect_ratio: f32,
    pdf_fit_page: bool,
    pdf_fullscreen: bool,
    pdf_page: u32,
    pdf_page_count: Option<u32>,
    pdf_zoom: f32,
    pdf_fit_width: bool,
    pdf_show_indexed_text: bool,
    pdf_error: Option<String>,
    vc_changes: Vec<studio_workspace::GitChange>,
    vc_branches: Vec<studio_workspace::GitBranch>,
    vc_remotes: Vec<studio_workspace::GitRemote>,
    vc_history: Vec<studio_workspace::GitCommit>,
    vc_loaded_root: Option<PathBuf>,
    vc_snapshot_operations: Vec<WorkspaceOperation>,
    active_vc_snapshot_operation: Option<u64>,
    vc_snapshot_status: Option<WorkspaceOperationStatus>,
    vc_action_operations: Vec<GitActionOperation>,
    vc_selected_path: Option<String>,
    vc_diff: String,
    vc_commit_message: String,
    vc_new_branch: String,
    vc_remote_name: String,
    vc_remote_url: String,
    vc_clone_url: String,
    vc_clone_destination: String,
    vc_error: Option<String>,
    vc_message: Option<String>,
    vc_remote_task: Option<GitRemoteTask>,
    vc_clone_pending_destination: Option<String>,
    pending_main_close: bool,
    large_log_view: Option<LargeLogView>,
    terminal_manager: TerminalManager,
    terminal_shells: Vec<ShellProfile>,
    terminal_shell_index: usize,
    terminal_selected: Option<TerminalSessionId>,
    terminal_names: BTreeMap<TerminalSessionId, String>,
    terminal_session_shells: BTreeMap<TerminalSessionId, ShellProfile>,
    terminal_rename: Option<TerminalSessionId>,
    terminal_rename_buffer: String,
    terminal_surface_focus: Option<TerminalSessionId>,
    terminal_status: BTreeMap<TerminalSessionId, String>,
    terminal_error: Option<String>,
    terminal_scrollback_offset: usize,
    terminal_last_sizes: BTreeMap<TerminalSessionId, TerminalSize>,
    global_search_focus: bool,
    editor_text_has_focus: bool,
    ai_question: String,
    ai_answer: String,
    ai_status: String,
    ai_receiver: Option<Receiver<AiUiMessage>>,
    ai_cancel: Option<CancellationToken>,
    ai_remote_consent: bool,
    ai_sources: Vec<SearchHit>,
    ai_citations: Vec<studio_ai::ValidatedCitation>,
    ai_conversation_workspace: String,
    ai_conversation_id: String,
    ai_conversation_title: String,
    ai_history: Vec<(String, String)>,
    ai_search_mode: studio_app::SearchMode,
    ai_assistant_mode: studio_ai::AssistantMode,
    ai_include_open_files: bool,
    ai_patch_plan: Option<studio_ai::PatchPlan>,
    ai_current_workspace_only: bool,
    ai_selected_labels: String,
}

struct PdfCacheKey {
    path: PathBuf,
    sha256: String,
    page: u32,
    width: u16,
}

struct PdfTexture {
    key: PdfCacheKey,
    page_count: u32,
    texture: egui::TextureHandle,
}

#[derive(Clone)]
struct LargeLogView {
    path: PathBuf,
    text: String,
    size_bytes: u64,
    truncated: bool,
}

impl StudioApp {
    fn new(context: &eframe::CreationContext<'_>) -> Self {
        context.egui_ctx.set_visuals(egui::Visuals::dark());
        let mut app = Self {
            state: StudioState {
                english: false,
                dark: true,
                settings: UserSettings::default(),
                workspace_path_draft: String::new(),
                application: None,
                database_summary: None,
                database_error: None,
                library_documents: Vec::new(),
                library_documents_error: None,
                library_archives: Vec::new(),
                library_archives_error: None,
                library_snapshot_operations: Vec::new(),
                active_library_snapshot_operation: None,
                library_snapshot_status: None,
                reader_operations: Vec::new(),
                active_reader_operation: None,
                reader_resolved_key: None,
                reader_resolved_document: None,
                reader_resolved_source_path: None,
                reader_resolved_error: None,
                reader_resolved_ready: false,
                query: String::new(),
                results: Vec::new(),
                selected: None,
                search_operations: Vec::new(),
                active_search_operation: None,
                search_status: None,
                search_error: None,
                workspace: None,
                workspace_error: None,
                scan_receiver: None,
                scan_cancel: None,
                scan_progress: None,
                scan_report: None,
                scan_error: None,
                settings_message: None,
                workspace_tree: WorkspaceTree::default(),
                editor_documents: Vec::new(),
                active_editor: None,
                pending_close_editor: None,
                editor_error: None,
                editor_find: String::new(),
                editor_replace: String::new(),
                editor_goto_line: String::new(),
                editor_selection_query: String::new(),
                goto_offset: None,
                requested_pane: None,
                editor_position: None,
                open_file_dialog: false,
                open_file_path: String::new(),
                about_dialog: false,
                editor_focus: None,
                font_size_applied: default_font_size(),
                pdf_renderer: None,
                pdf_cache: VecDeque::new(),
                pdf_request_id: 0,
                pdf_active_request: None,
                pdf_pending_key: None,
                pdf_outline: Vec::new(),
                pdf_outline_key: None,
                pdf_outline_pending: None,
                pdf_outline_error: None,
                pdf_outline_request_id: 0,
                pdf_page_aspect_ratio: 0.707,
                pdf_fit_page: false,
                pdf_fullscreen: false,
                pdf_page: 1,
                pdf_page_count: None,
                pdf_zoom: 1.0,
                pdf_fit_width: true,
                pdf_show_indexed_text: false,
                pdf_error: None,
                vc_changes: Vec::new(),
                vc_branches: Vec::new(),
                vc_remotes: Vec::new(),
                vc_history: Vec::new(),
                vc_loaded_root: None,
                vc_snapshot_operations: Vec::new(),
                active_vc_snapshot_operation: None,
                vc_snapshot_status: None,
                vc_action_operations: Vec::new(),
                vc_selected_path: None,
                vc_diff: String::new(),
                vc_commit_message: String::new(),
                vc_new_branch: String::new(),
                vc_remote_name: String::new(),
                vc_remote_url: String::new(),
                vc_clone_url: String::new(),
                vc_clone_destination: String::new(),
                vc_error: None,
                vc_message: None,
                vc_remote_task: None,
                vc_clone_pending_destination: None,
                pending_main_close: false,
                large_log_view: None,
                terminal_manager: TerminalManager::default(),
                terminal_shells: discover_shells(),
                terminal_shell_index: 0,
                terminal_selected: None,
                terminal_names: BTreeMap::new(),
                terminal_session_shells: BTreeMap::new(),
                terminal_rename: None,
                terminal_rename_buffer: String::new(),
                terminal_surface_focus: None,
                terminal_status: BTreeMap::new(),
                terminal_error: None,
                terminal_scrollback_offset: 0,
                terminal_last_sizes: BTreeMap::new(),
                global_search_focus: false,
                editor_text_has_focus: false,
                ai_question: String::new(),
                ai_answer: String::new(),
                ai_status: "Provider locale non configurato".into(),
                ai_receiver: None,
                ai_cancel: None,
                ai_remote_consent: false,
                ai_sources: Vec::new(),
                ai_citations: Vec::new(),
                ai_conversation_workspace: String::new(),
                ai_conversation_id: "session-initial".into(),
                ai_conversation_title: "Conversazione".into(),
                ai_history: Vec::new(),
                ai_search_mode: studio_app::SearchMode::DocumentationAndCode,
                ai_assistant_mode: studio_ai::AssistantMode::Ask,
                ai_include_open_files: false,
                ai_patch_plan: None,
                ai_current_workspace_only: false,
                ai_selected_labels: String::new(),
            },
            dock: DockState::new(Pane::DEFAULT_LAYOUT.to_vec()),
        };
        app.state.load_settings();
        app.state.workspace_path_draft = app.state.settings.workspace_path.clone();
        app.state.terminal_manager =
            TerminalManager::new(app.state.settings.terminal_scrollback_rows as usize);
        if !app.state.settings.workspace_path.trim().is_empty() {
            app.state
                .workspace_tree
                .set_root(Path::new(&app.state.settings.workspace_path));
            app.state.workspace_tree.restore(
                &app.state.settings.workspace_tree_expanded,
                app.state.settings.workspace_tree_selected.as_deref(),
            );
        }
        app.restore_layout();
        app.state.connect_database();
        app
    }

    fn nav(&mut self, pane: Pane) {
        if pane != Pane::Editor {
            self.state.editor_text_has_focus = false;
        }
        activate_or_reopen(&mut self.dock, pane);
    }

    fn restore_layout(&mut self) {
        if let Some(serialized) = self.state.settings.dock_state.clone()
            && let Ok(dock) =
                serde_json::from_value::<DockState<Pane>>(normalize_dock_state(serialized))
        {
            self.dock = migrate_workspace_pane(dock);
            return;
        }
        if let Some(layout) = &self.state.settings.dock_layout {
            if layout == &Pane::ALL {
                self.dock = DockState::new(Pane::DEFAULT_LAYOUT.to_vec());
                self.state.settings.dock_layout = Some(Pane::DEFAULT_LAYOUT.to_vec());
                self.state.save_settings();
                return;
            }
            let mut unique = Vec::new();
            for pane in layout {
                let pane = if *pane == Pane::Workspace {
                    Pane::Editor
                } else {
                    *pane
                };
                if !unique.contains(&pane) {
                    unique.push(pane);
                }
            }
            self.dock = DockState::new(unique);
            return;
        }
        self.dock = DockState::new(Pane::DEFAULT_LAYOUT.to_vec());
    }

    fn reset_layout(&mut self) {
        self.dock = DockState::new(Pane::DEFAULT_LAYOUT.to_vec());
        self.state.settings.dock_layout = Some(Pane::DEFAULT_LAYOUT.to_vec());
        self.state.settings.dock_state = serde_json::to_value(&self.dock).ok();
        self.state.save_settings();
    }

    fn handle_menu_action(&mut self, action: MenuAction) {
        match action {
            MenuAction::OpenWorkspace => self.nav(Pane::Editor),
            MenuAction::OpenFile => {
                self.state.open_file_dialog = true;
                self.nav(Pane::Editor);
            }
            MenuAction::Save => {
                if let Some(index) = self.state.active_editor
                    && let Some(document) = self.state.editor_documents.get_mut(index)
                {
                    match document.save() {
                        Ok(()) => self.state.editor_error = None,
                        Err(error) => self.state.editor_error = Some(error.to_string()),
                    }
                }
            }
            MenuAction::CloseFile => {
                if let Some(index) = self.state.active_editor {
                    if editor_tab_requires_confirmation(&self.state.editor_documents[index]) {
                        self.state.pending_close_editor = Some(index);
                    } else {
                        self.state.editor_documents.remove(index);
                        self.state.active_editor = if self.state.editor_documents.is_empty() {
                            None
                        } else {
                            Some(index.min(self.state.editor_documents.len() - 1))
                        };
                    }
                }
            }
            MenuAction::Find => {
                self.nav(Pane::Editor);
                self.state.editor_focus = Some(EditorCommand::Find);
            }
            MenuAction::Replace => {
                self.nav(Pane::Editor);
                self.state.editor_focus = Some(EditorCommand::Replace);
            }
            MenuAction::GoToLine => {
                self.nav(Pane::Editor);
                self.state.editor_focus = Some(EditorCommand::GoToLine);
            }
            MenuAction::ResetLayout => self.reset_layout(),
            MenuAction::ZoomIn => self.adjust_zoom(25),
            MenuAction::ZoomOut => self.adjust_zoom(-25),
            MenuAction::ZoomReset => {
                self.state.settings.ui_scale_percent = default_ui_scale();
                self.state.save_settings();
            }
            MenuAction::RefreshExplorer => self.state.refresh_tree(),
            MenuAction::IndexWorkspace => self.state.start_workspace_index(),
            MenuAction::TerminalNew => {
                self.state.start_terminal();
                self.nav(Pane::Terminal);
            }
            MenuAction::TerminalToggle => self.nav(Pane::Terminal),
            MenuAction::About => self.state.about_dialog = true,
            MenuAction::Pane(id) => {
                if let Some(pane) = Pane::from_id(id) {
                    self.nav(pane);
                }
            }
        }
    }

    fn adjust_zoom(&mut self, delta: i16) {
        self.state.settings.ui_scale_percent = self
            .state
            .settings
            .ui_scale_percent
            .saturating_add_signed(delta)
            .clamp(100, 200);
        self.state.save_settings();
    }
}

fn activate_or_reopen(dock: &mut DockState<Pane>, pane: Pane) {
    let pane = if pane == Pane::Workspace {
        Pane::Editor
    } else {
        pane
    };
    if let Some(path) = dock.find_tab(&pane) {
        let _ = dock.set_active_tab(path);
    } else {
        dock.push_to_focused_leaf(pane);
    }
}

fn migrate_workspace_pane(mut dock: DockState<Pane>) -> DockState<Pane> {
    let had_editor = dock.find_tab(&Pane::Editor).is_some();
    loop {
        let legacy_workspace = dock
            .iter_all_tabs()
            .find(|(_, pane)| **pane == Pane::Workspace)
            .map(|(path, _)| path);
        let Some(path) = legacy_workspace else {
            break;
        };
        let _ = dock.remove_tab(path);
    }
    if !had_editor {
        dock.push_to_focused_leaf(Pane::Editor);
    }
    dock
}

fn persisted_panes(dock: &DockState<Pane>) -> Vec<Pane> {
    let mut panes = Vec::new();
    for (_, pane) in dock.iter_all_tabs() {
        if !panes.contains(pane) {
            panes.push(*pane);
        }
    }
    panes
}

fn normalize_dock_state(mut value: serde_json::Value) -> serde_json::Value {
    fn visit(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(object) => {
                for (key, child) in object.iter_mut() {
                    if matches!(key.as_str(), "x" | "y") && child.is_null() {
                        *child = serde_json::json!(0.0);
                    } else {
                        visit(child);
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for child in items {
                    visit(child);
                }
            }
            _ => {}
        }
    }
    visit(&mut value);
    value
}

fn configured_exclusions(value: &str) -> Vec<String> {
    let mut names: Vec<String> = [
        ".git",
        "target",
        ".specweave",
        "node_modules",
        "__pycache__",
        "_audit",
        "audit",
        "reports",
        "logs",
        "cache",
        "backups",
        "downloads",
        "quarantine",
        ".vendor",
        ".dependency-bootstrap",
        "dist",
        "build",
        "bin",
        "obj",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect();
    names.extend(
        value
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(str::to_owned),
    );
    names.sort();
    names.dedup();
    names
}

fn normalize_terminal_session_name(id: TerminalSessionId, value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        format!("Session {id}")
    } else {
        value.chars().take(64).collect()
    }
}

fn editor_tab_index_for_file(documents: &[EditorDocument], path: &Path) -> Option<usize> {
    let path = path.canonicalize().ok()?;
    documents
        .iter()
        .position(|document| document.path.canonicalize().ok().as_deref() == Some(path.as_path()))
}

fn editor_tab_caption(document: &EditorDocument) -> String {
    let relative_depth = document.relative_path.components().count();
    let project = document
        .path
        .ancestors()
        .nth(relative_depth)
        .and_then(Path::file_name)
        .unwrap_or_default()
        .to_string_lossy();
    format!("{project} · {}", document.relative_path.display())
}

fn configured_extensions(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|extension| !extension.is_empty())
        .map(|extension| extension.trim_start_matches('.').to_ascii_lowercase())
        .collect()
}

impl StudioState {
    fn start_terminal(&mut self) {
        let Some(shell) = self.terminal_shells.get(self.terminal_shell_index).cloned() else {
            self.terminal_error = Some("No supported shell was found on PATH.".into());
            return;
        };
        let root = PathBuf::from(&self.settings.workspace_path);
        if self.settings.workspace_path.trim().is_empty() {
            self.terminal_error = Some("Select a workspace before opening a terminal.".into());
            return;
        }
        match self.terminal_manager.start_session(
            &shell,
            &root,
            None,
            TerminalSize {
                columns: 100,
                rows: 30,
                pixel_width: 0,
                pixel_height: 0,
            },
        ) {
            Ok(id) => {
                self.terminal_selected = Some(id);
                self.terminal_names.insert(id, format!("Session {id}"));
                self.terminal_session_shells.insert(id, shell.clone());
                self.terminal_status.insert(id, "Starting…".into());
                self.terminal_last_sizes.remove(&id);
                self.terminal_scrollback_offset = 0;
                self.terminal_error = None;
                self.terminal_surface_focus = Some(id);
                self.requested_pane = Some(Pane::Terminal);
            }
            Err(error) => self.terminal_error = Some(error),
        }
    }

    fn poll_terminal(&mut self, context: &egui::Context) {
        let ids = self.terminal_manager.session_ids();
        let mut events = Vec::new();
        for id in &ids {
            while let Ok(event) = self.terminal_manager.try_event(*id) {
                events.push((*id, event));
            }
        }
        for (id, event) in events {
            match event {
                studio_terminal::TerminalEvent::Started => {
                    self.terminal_status.insert(id, "Running".into());
                }
                studio_terminal::TerminalEvent::Exited {
                    exit_code,
                    success,
                    signal,
                } => {
                    let is_windows_powershell_host_failure = !success
                        && exit_code == 0xffff_0000
                        && self
                            .terminal_session_shells
                            .get(&id)
                            .is_some_and(|shell| shell.name == "Windows PowerShell");
                    if !success
                        && !is_windows_powershell_host_failure
                        && self.terminal_error.is_none()
                        && let Some(shell) = self.terminal_session_shells.get(&id)
                    {
                        self.terminal_error = Some(format!(
                            "{} ({}) with arguments {:?} exited with code {exit_code}; original process output remains visible in the terminal.",
                            shell.name,
                            shell.executable.display(),
                            shell.arguments
                        ));
                    }
                    let state = if is_windows_powershell_host_failure {
                        if self.english {
                            self.terminal_error = Some("Windows PowerShell could not initialize its .NET console host (0xFFFF0000). Read the shell output for the ServicePointManager detail; use Command Prompt or install PowerShell 7 (pwsh).".into());
                            "PowerShell initialization failed (0xFFFF0000)".into()
                        } else {
                            self.terminal_error = Some("Windows PowerShell non è riuscito a inizializzare la console .NET (0xFFFF0000). Leggi l’output per il dettaglio ServicePointManager; usa Prompt dei comandi o installa PowerShell 7 (pwsh).".into());
                            "Inizializzazione PowerShell non riuscita (0xFFFF0000)".into()
                        }
                    } else if success {
                        format!("Exited ({exit_code})")
                    } else if let Some(signal) = signal {
                        format!("Terminated by {signal}")
                    } else {
                        format!("Failed ({exit_code})")
                    };
                    self.terminal_status.insert(id, state);
                }
                studio_terminal::TerminalEvent::Error(error) => {
                    self.terminal_error = Some(error.clone());
                    self.terminal_status.insert(id, format!("Error: {error}"));
                }
                studio_terminal::TerminalEvent::Closed => {
                    self.terminal_status
                        .entry(id)
                        .or_insert_with(|| "Closed".into());
                }
            }
            context.request_repaint();
        }
        if !ids.is_empty() {
            context.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn open_editor_file(&mut self, relative: &Path) {
        if relative.is_absolute()
            || relative.components().any(|component| {
                matches!(
                    component,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            })
        {
            self.editor_error =
                Some("File path must be relative to the selected workspace.".into());
            return;
        }
        let candidate = PathBuf::from(&self.settings.workspace_path).join(relative);
        if let Some(index) = editor_tab_index_for_file(&self.editor_documents, &candidate) {
            self.active_editor = Some(index);
            self.requested_pane = Some(Pane::Editor);
            return;
        }
        let generic_text = candidate
            .extension()
            .and_then(|ext| ext.to_str())
            .is_none_or(|ext| matches!(ext.to_ascii_lowercase().as_str(), "log" | "txt"))
            || candidate.extension().is_none();
        if generic_text
            && let Ok(path) = candidate.canonicalize()
            && let Ok(root) = PathBuf::from(&self.settings.workspace_path).canonicalize()
            && path.starts_with(root)
            && let Ok(metadata) = path.metadata()
            && metadata.is_file()
            && metadata.len() > DEFAULT_MAX_EDITOR_BYTES
        {
            const TAIL_BYTES: u64 = 1_048_576;
            let (text, truncated) = match read_log_tail(&path, TAIL_BYTES) {
                Ok(result) => result,
                Err(error) => {
                    self.editor_error = Some(error);
                    return;
                }
            };
            self.large_log_view = Some(LargeLogView {
                path: relative.to_path_buf(),
                text,
                size_bytes: metadata.len(),
                truncated,
            });
            self.active_editor = None;
            self.editor_error = None;
            self.requested_pane = Some(Pane::Editor);
            return;
        }
        self.large_log_view = None;
        match StudioApplication::default().open_workspace_file(
            &self.settings.workspace_path,
            relative,
            configured_exclusions(&self.settings.excluded_directories),
            configured_extensions(&self.settings.excluded_extensions),
            DEFAULT_MAX_EDITOR_BYTES,
        ) {
            Ok(document) => {
                self.editor_documents.push(document);
                self.active_editor = Some(self.editor_documents.len() - 1);
                self.editor_error = None;
                self.requested_pane = Some(Pane::Editor);
            }
            Err(error) => self.editor_error = Some(error.to_string()),
        }
    }

    fn open_search_hit(&mut self, hit: &SearchHit) {
        self.selected = Some(hit.clone());
        if hit.source_type == "SOURCE_CODE" {
            match StudioApplication::workspace_identity(&self.settings.workspace_path) {
                Ok(identity) if identity == hit.library_id => {}
                Ok(_) => {
                    self.editor_error =
                        Some("Il risultato appartiene a un altro workspace.".into());
                    return;
                }
                Err(error) => {
                    self.editor_error = Some(error.to_string());
                    return;
                }
            }
            self.open_editor_file(Path::new(&hit.path));
        } else {
            self.pdf_page = hit
                .locator
                .split("page:")
                .last()
                .and_then(|value| value.split([':', '#']).next())
                .and_then(|value| value.parse::<u32>().ok())
                .filter(|page| *page > 0)
                .unwrap_or_else(|| {
                    self.settings
                        .pdf_last_pages
                        .get(&hit.document_id)
                        .copied()
                        .unwrap_or(1)
                });
            self.pdf_error = None;
            self.pdf_pending_key = None;
            self.pdf_outline_key = None;
            self.pdf_outline_pending = None;
            self.pdf_outline.clear();
            self.pdf_outline_error = None;
            self.requested_pane = Some(Pane::Reader);
        }
        if hit.source_type == "SOURCE_CODE"
            && let Some(line) = hit
                .locator
                .split("#lines:")
                .nth(1)
                .and_then(|value| value.split(['-', '#']).next())
                .and_then(|value| value.parse::<usize>().ok())
            && let Some(document) = self
                .active_editor
                .and_then(|index| self.editor_documents.get(index))
        {
            self.goto_offset = document.offset_of_line(line).ok();
        }
    }

    fn refresh_tree(&mut self) {
        let root = PathBuf::from(&self.settings.workspace_path);
        self.choose_workspace_root();
        let excluded = configured_exclusions(&self.settings.excluded_directories);
        let extensions = configured_extensions(&self.settings.excluded_extensions);
        let app = StudioApplication::default();
        let result = self.workspace_tree.refresh(|directory| {
            app.explore_workspace(
                &root,
                directory.strip_prefix(&root).unwrap_or(directory),
                excluded.clone(),
                extensions.clone(),
            )
        });
        self.workspace_error = result.err().map(|error| error.to_string());
    }

    fn choose_workspace_root(&mut self) {
        let root = PathBuf::from(&self.settings.workspace_path);
        if self.workspace_tree.root() != Some(root.as_path()) {
            self.workspace_tree.set_root(&root);
            self.settings.workspace_tree_expanded.clear();
            self.settings.workspace_tree_selected = None;
        }
    }

    fn activate_workspace_root(&mut self) {
        let candidate = PathBuf::from(self.workspace_path_draft.trim());
        match candidate.canonicalize() {
            Ok(root) if root.is_dir() => {
                self.settings.workspace_path = root.to_string_lossy().into_owned();
                self.workspace_path_draft = self.settings.workspace_path.clone();
                self.workspace_tree.set_root(&root);
                self.settings.workspace_tree_expanded.clear();
                self.settings.workspace_tree_selected = None;
                self.refresh_tree();
                self.inspect_workspace();
                self.save_settings();
            }
            _ => {
                self.workspace_path_draft = self.settings.workspace_path.clone();
                self.workspace_error = Some("Select an existing project folder.".into());
            }
        }
    }

    fn settings_path(&self) -> PathBuf {
        std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("config/specweave-settings.json")
    }

    fn load_settings(&mut self) {
        let path = self.settings_path();
        match std::fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice::<UserSettings>(&bytes) {
                Ok(settings) => {
                    if settings.schema_version > 2 {
                        self.settings_message = Some(format!(
                            "Settings schema {} is newer than supported schema 2; the file was preserved and settings were not loaded.",
                            settings.schema_version
                        ));
                        return;
                    }
                    if std::env::var_os("SPECWEAVE_DATABASE").is_none() {
                        self.settings.database_path = settings.database_path;
                    }
                    if std::env::var_os("SPECWEAVE_LIBRARY").is_none() {
                        self.settings.library_root = settings.library_root;
                    }
                    self.settings.workspace_path = settings.workspace_path;
                    self.settings.max_text_bytes = settings.max_text_bytes.clamp(1, 1_073_741_824);
                    self.settings.ui_scale_percent = settings.ui_scale_percent.clamp(100, 200);
                    self.settings.font_size = settings.font_size.clamp(12, 32);
                    self.settings.editor_font_size = settings.editor_font_size.clamp(10, 32);
                    self.settings.reader_font_size = settings.reader_font_size.clamp(10, 36);
                    self.settings.high_contrast = settings.high_contrast;
                    self.settings.large_controls = settings.large_controls;
                    self.settings.pdf_zoom = if settings.pdf_zoom.is_finite() {
                        settings.pdf_zoom.clamp(0.5, 4.0)
                    } else {
                        default_pdf_zoom()
                    };
                    self.settings.pdf_last_pages = settings.pdf_last_pages;
                    self.pdf_zoom = self.settings.pdf_zoom;
                    self.settings.terminal_font_size = settings.terminal_font_size.clamp(10, 30);
                    self.settings.terminal_scrollback_rows =
                        settings.terminal_scrollback_rows.clamp(100, 50_000);
                }
                Err(error) => {
                    self.settings_message = Some(format!("Settings file is invalid: {error}"))
                }
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                self.settings_message = Some(format!("Settings could not be read: {error}"))
            }
        }
    }

    fn save_settings(&mut self) {
        let path = self.settings_path();
        let result = (|| -> Result<(), String> {
            let parent = path.parent().ok_or("Settings path has no parent")?;
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            let bytes =
                serde_json::to_vec_pretty(&self.settings).map_err(|error| error.to_string())?;
            let file_name = path
                .file_name()
                .ok_or("Settings file has no name")?
                .to_string_lossy();
            let suffix = std::process::id();
            let temporary = parent.join(format!("{file_name}.new-{suffix}"));
            let backup = parent.join(format!("{file_name}.old-{suffix}"));
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temporary)
                .map_err(|error| error.to_string())?;
            file.write_all(&bytes).map_err(|error| error.to_string())?;
            file.sync_all().map_err(|error| error.to_string())?;
            drop(file);
            if path.exists() {
                std::fs::rename(&path, &backup).map_err(|error| error.to_string())?;
                if let Err(error) = std::fs::rename(&temporary, &path) {
                    let _ = std::fs::rename(&backup, &path);
                    return Err(error.to_string());
                }
                std::fs::remove_file(backup).map_err(|error| error.to_string())?;
            } else {
                std::fs::rename(&temporary, &path).map_err(|error| error.to_string())?;
            }
            Ok(())
        })();
        self.settings_message = Some(match result {
            Ok(()) => if self.english {
                "Settings saved"
            } else {
                "Impostazioni salvate"
            }
            .into(),
            Err(error) => format!("Settings error: {error}"),
        });
    }

    fn connect_database(&mut self) {
        for operation in &mut self.search_operations {
            operation.cancel();
        }
        self.active_search_operation = None;
        self.search_status = None;
        self.search_error = None;
        if let Some(cancellation) = &self.scan_cancel {
            cancellation.cancel();
        }
        for operation in &mut self.library_snapshot_operations {
            operation.cancel();
        }
        self.active_library_snapshot_operation = None;
        self.library_snapshot_status = None;
        self.library_documents.clear();
        self.library_documents_error = None;
        self.library_archives.clear();
        self.library_archives_error = None;
        for operation in &mut self.reader_operations {
            operation.cancel();
        }
        self.active_reader_operation = None;
        self.reader_resolved_key = None;
        self.reader_resolved_document = None;
        self.reader_resolved_source_path = None;
        self.reader_resolved_error = None;
        self.reader_resolved_ready = false;
        self.application = None;
        self.database_summary = None;
        self.results.clear();
        self.selected = None;
        self.scan_report = None;
        self.database_error = None;
        match StudioApplication::connect(&self.settings.database_path) {
            Ok(application) => {
                self.application = Some(application);
                self.refresh_library();
            }
            Err(error) => self.database_error = Some(error.to_string()),
        }
    }

    fn refresh_library(&mut self) {
        for operation in &mut self.library_snapshot_operations {
            operation.cancel();
        }
        self.active_library_snapshot_operation = None;
        let Some(application) = &self.application else {
            self.library_snapshot_status = None;
            return;
        };
        match application.start_library_snapshot(LibrarySnapshotRequest::new(500, 0)) {
            Ok(operation) => {
                self.active_library_snapshot_operation = Some(operation.id());
                self.library_snapshot_status = Some(LibraryOperationStatus::Queued);
                self.library_snapshot_operations.push(operation);
            }
            Err(error) => {
                self.library_snapshot_status = Some(LibraryOperationStatus::Failed);
                self.database_error = Some(error.to_string());
            }
        }
    }

    fn request_resolve_label(&mut self, label: &str) {
        let library_root = PathBuf::from(&self.settings.library_root);
        let key = (label.to_owned(), library_root.clone());
        if self.reader_resolved_key.as_ref() == Some(&key) {
            return;
        }
        for operation in &mut self.reader_operations {
            operation.cancel();
        }
        self.active_reader_operation = None;
        self.reader_resolved_key = Some(key);
        self.reader_resolved_document = None;
        self.reader_resolved_source_path = None;
        self.reader_resolved_error = None;
        self.reader_resolved_ready = false;
        let Some(application) = &self.application else {
            self.reader_resolved_error = Some("Database non connesso".into());
            self.reader_resolved_ready = true;
            return;
        };
        match application.start_reader_operation(ReaderRequest::ResolveLabel {
            label: label.to_owned(),
            library_root,
        }) {
            Ok(operation) => {
                self.active_reader_operation = Some(operation.id());
                self.reader_operations.push(operation);
            }
            Err(error) => {
                self.reader_resolved_error = Some(error.to_string());
                self.reader_resolved_ready = true;
            }
        }
    }

    fn request_first_document_reference(&mut self, document_id: &str) {
        for operation in &mut self.reader_operations {
            operation.cancel();
        }
        self.active_reader_operation = None;
        let Some(application) = &self.application else {
            self.database_error = Some("Database non connesso".into());
            return;
        };
        match application.start_reader_operation(ReaderRequest::FirstDocumentReference {
            document_id: document_id.to_owned(),
        }) {
            Ok(operation) => {
                self.active_reader_operation = Some(operation.id());
                self.reader_operations.push(operation);
            }
            Err(error) => {
                self.database_error = Some(error.to_string());
            }
        }
    }

    fn run_search(&mut self) {
        for operation in &mut self.search_operations {
            operation.cancel();
        }
        self.active_search_operation = None;
        let Some(application) = &self.application else {
            self.results.clear();
            self.selected = None;
            self.search_status = Some(SearchOperationStatus::Failed);
            self.search_error = Some("Nessun database Studio connesso".into());
            return;
        };
        match application.start_search_operation(SearchRequest::new(self.query.clone(), 100)) {
            Ok(operation) => {
                self.active_search_operation = Some(operation.id());
                self.search_status = Some(SearchOperationStatus::Queued);
                self.search_error = None;
                self.search_operations.push(operation);
            }
            Err(error) => {
                self.active_search_operation = None;
                self.search_status = Some(SearchOperationStatus::Failed);
                self.search_error = Some(error.to_string());
            }
        }
    }

    fn cancel_search(&mut self) {
        if let Some(active) = self.active_search_operation
            && let Some(operation) = self
                .search_operations
                .iter_mut()
                .find(|operation| operation.id() == active)
        {
            operation.cancel();
            self.search_status = Some(SearchOperationStatus::Cancelling);
        }
    }

    fn inspect_workspace(&mut self) {
        let root = PathBuf::from(&self.settings.workspace_path);
        for operation in &mut self.vc_snapshot_operations {
            operation.cancel();
        }
        if root.as_os_str().is_empty() {
            self.active_vc_snapshot_operation = None;
            self.vc_snapshot_status = None;
            self.vc_loaded_root = None;
            self.workspace = None;
            self.workspace_error = None;
            self.vc_remotes.clear();
            self.vc_branches.clear();
            self.vc_changes.clear();
            self.vc_history.clear();
            return;
        }
        let operation = StudioApplication::start_workspace_snapshot(WorkspaceSnapshotRequest::new(
            root.clone(),
            20,
        ));
        self.active_vc_snapshot_operation = Some(operation.id());
        self.vc_snapshot_status = Some(WorkspaceOperationStatus::Queued);
        self.vc_loaded_root = Some(root);
        self.vc_snapshot_operations.push(operation);
    }

    fn start_scan(&mut self) {
        let root = PathBuf::from(&self.settings.library_root);
        let cache = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("data/cache/library-scan.json");
        self.start_index(root, "local-library".into(), cache, false);
    }

    fn start_workspace_index(&mut self) {
        match StudioApplication::workspace_identity(&self.settings.workspace_path) {
            Ok(identity) => {
                let cache = std::env::current_exe()
                    .ok()
                    .and_then(|path| path.parent().map(Path::to_path_buf))
                    .unwrap_or_else(|| PathBuf::from("."))
                    .join(format!("data/cache/{identity}-scan.json"));
                self.start_index(
                    PathBuf::from(&self.settings.workspace_path),
                    identity,
                    cache,
                    true,
                );
            }
            Err(error) => self.scan_error = Some(error.to_string()),
        }
    }

    fn start_index(&mut self, root: PathBuf, namespace: String, cache: PathBuf, workspace: bool) {
        if self.scan_receiver.is_some() {
            return;
        }
        if self.application.is_none() {
            self.scan_error =
                Some("Connect a valid native Studio database before indexing.".into());
            return;
        }
        let mut config = ScanConfig::new(root, cache);
        config.max_text_bytes = self.settings.max_text_bytes;
        config
            .excluded_directories
            .extend(configured_exclusions(&self.settings.excluded_directories));
        config
            .excluded_extensions
            .extend(configured_extensions(&self.settings.excluded_extensions));
        let database_path = PathBuf::from(&self.settings.database_path);
        let library_id = namespace;
        let cancellation = CancellationToken::default();
        let worker_token = cancellation.clone();
        let (sender, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("specweave-library-indexer".into())
            .spawn(move || {
                let report = StudioApplication::connect(&database_path)
                    .and_then(|application| {
                        let run_index = |progress| {
                            if sender
                                .send(ScanMessage {
                                    progress: Some(progress),
                                    report: None,
                                })
                                .is_err()
                            {
                                worker_token.cancel();
                            }
                        };
                        if workspace {
                            application.index_workspace(
                                &library_id,
                                &config,
                                &worker_token,
                                run_index,
                            )
                        } else {
                            application.index_library(
                                &config,
                                &library_id,
                                &worker_token,
                                run_index,
                            )
                        }
                    })
                    .map_err(|error| error.to_string());
                let _ = sender.send(ScanMessage {
                    progress: None,
                    report: Some(report),
                });
            });
        if let Err(error) = worker {
            self.scan_error = Some(format!("Unable to start indexing worker: {error}"));
            return;
        }
        self.scan_cancel = Some(cancellation);
        self.scan_receiver = Some(receiver);
        self.scan_progress = None;
        self.scan_report = None;
        self.scan_error = None;
    }

    fn poll_scan(&mut self, context: &egui::Context) {
        let Some(receiver) = &self.scan_receiver else {
            return;
        };
        loop {
            match receiver.try_recv() {
                Ok(message) => {
                    if let Some(progress) = message.progress {
                        self.scan_progress = Some(progress);
                        context.request_repaint();
                    }
                    if let Some(report) = message.report {
                        match report {
                            Ok(report) => {
                                self.scan_report = Some(report);
                                self.refresh_library();
                            }
                            Err(error) => self.scan_error = Some(error),
                        }
                        self.scan_receiver = None;
                        self.scan_cancel = None;
                        self.scan_progress = None;
                        context.request_repaint();
                        break;
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.scan_error = Some("Background scan stopped unexpectedly".into());
                    self.scan_receiver = None;
                    self.scan_cancel = None;
                    self.scan_progress = None;
                    context.request_repaint();
                    break;
                }
            }
        }
    }

    fn poll_search(&mut self, context: &egui::Context) {
        let mut finished = Vec::new();
        for operation in &mut self.search_operations {
            loop {
                match operation.try_recv() {
                    Ok(Some(SearchOperationEvent::Started { operation_id, .. })) => {
                        if self.active_search_operation == Some(operation_id) {
                            self.search_status = Some(SearchOperationStatus::Running);
                        }
                    }
                    Ok(Some(SearchOperationEvent::Finished {
                        operation_id,
                        result,
                    })) => {
                        finished.push(operation_id);
                        if self.active_search_operation == Some(operation_id) {
                            match result {
                                Ok(response) => {
                                    self.results = response.hits;
                                    self.selected = None;
                                    self.search_status = Some(SearchOperationStatus::Completed);
                                    self.search_error = None;
                                }
                                Err(ApplicationOperationError::Cancelled) => {
                                    self.search_status = Some(SearchOperationStatus::Cancelled);
                                }
                                Err(error) => {
                                    self.search_status = Some(SearchOperationStatus::Failed);
                                    self.search_error = Some(error.to_string());
                                }
                            }
                            self.active_search_operation = None;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        if self.active_search_operation == Some(operation.id()) {
                            self.active_search_operation = None;
                            self.search_status = Some(SearchOperationStatus::Failed);
                            self.search_error = Some(error.to_string());
                        }
                        finished.push(operation.id());
                        break;
                    }
                }
            }
        }
        self.search_operations
            .retain(|operation| !finished.contains(&operation.id()));
        if !self.search_operations.is_empty() {
            context.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn poll_library(&mut self, context: &egui::Context) {
        let mut finished = Vec::new();
        for operation in &mut self.library_snapshot_operations {
            loop {
                match operation.try_recv() {
                    Ok(Some(LibraryOperationEvent::Started { operation_id })) => {
                        if self.active_library_snapshot_operation == Some(operation_id) {
                            self.library_snapshot_status = Some(LibraryOperationStatus::Running);
                        }
                    }
                    Ok(Some(LibraryOperationEvent::Finished {
                        operation_id,
                        result,
                    })) => {
                        finished.push(operation_id);
                        if self.active_library_snapshot_operation == Some(operation_id) {
                            match result {
                                Ok(snapshot) => {
                                    let snapshot = *snapshot;
                                    self.database_summary = snapshot.summary;
                                    self.library_documents = snapshot.documents;
                                    self.library_documents_error = snapshot.documents_error;
                                    self.library_archives = snapshot.archives;
                                    self.library_archives_error = snapshot.archives_error;
                                    self.library_snapshot_status =
                                        Some(LibraryOperationStatus::Completed);
                                }
                                Err(ApplicationOperationError::Cancelled) => {
                                    self.library_snapshot_status =
                                        Some(LibraryOperationStatus::Cancelled);
                                }
                                Err(error) => {
                                    self.library_snapshot_status =
                                        Some(LibraryOperationStatus::Failed);
                                    self.database_error = Some(error.to_string());
                                }
                            }
                            self.active_library_snapshot_operation = None;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        if self.active_library_snapshot_operation == Some(operation.id()) {
                            self.active_library_snapshot_operation = None;
                            self.library_snapshot_status = Some(LibraryOperationStatus::Failed);
                            self.database_error = Some(error.to_string());
                        }
                        finished.push(operation.id());
                        break;
                    }
                }
            }
        }
        self.library_snapshot_operations
            .retain(|operation| !finished.contains(&operation.id()));
        if !self.library_snapshot_operations.is_empty() {
            context.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn poll_reader(&mut self, context: &egui::Context) {
        let mut finished = Vec::new();
        let mut hit_to_open: Option<SearchHit> = None;
        for operation in &mut self.reader_operations {
            loop {
                match operation.try_recv() {
                    Ok(Some(ReaderOperationEvent::Started { .. })) => {}
                    Ok(Some(ReaderOperationEvent::Finished {
                        operation_id,
                        result,
                    })) => {
                        finished.push(operation_id);
                        if self.active_reader_operation == Some(operation_id) {
                            match result {
                                Ok(response) => match *response {
                                    ReaderResponse::ResolvedLabel {
                                        label,
                                        library_root,
                                        document,
                                        source_path,
                                    } => {
                                        if self.reader_resolved_key.as_ref()
                                            == Some(&(label, library_root))
                                        {
                                            self.reader_resolved_document =
                                                document.map(|doc| *doc);
                                            self.reader_resolved_source_path = source_path;
                                            self.reader_resolved_error = None;
                                            self.reader_resolved_ready = true;
                                        }
                                    }
                                    ReaderResponse::FirstDocumentReference { hit, .. } => {
                                        if let Some(hit) = hit {
                                            hit_to_open = Some(*hit);
                                        } else {
                                            self.database_error = Some(
                                                "Il documento non ha riferimenti indicizzati nella revisione corrente."
                                                    .into(),
                                            );
                                        }
                                    }
                                },
                                Err(ApplicationOperationError::Cancelled) => {}
                                Err(error) => {
                                    self.reader_resolved_error = Some(error.to_string());
                                    self.reader_resolved_ready = true;
                                }
                            }
                            self.active_reader_operation = None;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        if self.active_reader_operation == Some(operation.id()) {
                            self.active_reader_operation = None;
                            self.reader_resolved_error = Some(error.to_string());
                            self.reader_resolved_ready = true;
                        }
                        finished.push(operation.id());
                        break;
                    }
                }
            }
        }
        self.reader_operations
            .retain(|operation| !finished.contains(&operation.id()));
        if let Some(hit) = hit_to_open {
            self.open_search_hit(&hit);
        }
        if !self.reader_operations.is_empty() {
            context.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn poll_workspace(&mut self, context: &egui::Context) {
        let mut finished = Vec::new();
        for operation in &mut self.vc_snapshot_operations {
            loop {
                match operation.try_recv() {
                    Ok(Some(WorkspaceOperationEvent::Started { operation_id, .. })) => {
                        if self.active_vc_snapshot_operation == Some(operation_id) {
                            self.vc_snapshot_status = Some(WorkspaceOperationStatus::Running);
                        }
                    }
                    Ok(Some(WorkspaceOperationEvent::Finished {
                        operation_id,
                        result,
                    })) => {
                        finished.push(operation_id);
                        if self.active_vc_snapshot_operation == Some(operation_id) {
                            match result {
                                Ok(snapshot) => {
                                    let snapshot = *snapshot;
                                    self.workspace = snapshot.status;
                                    self.workspace_error = snapshot.status_error;
                                    self.vc_remotes = snapshot.remotes;
                                    self.vc_branches = snapshot.branches;
                                    self.vc_changes = snapshot.changes;
                                    self.vc_history = snapshot.history;
                                    self.vc_error = snapshot.git_error;
                                    self.vc_snapshot_status =
                                        Some(WorkspaceOperationStatus::Completed);
                                }
                                Err(ApplicationOperationError::Cancelled) => {
                                    self.vc_snapshot_status =
                                        Some(WorkspaceOperationStatus::Cancelled);
                                }
                                Err(error) => {
                                    self.vc_snapshot_status =
                                        Some(WorkspaceOperationStatus::Failed);
                                    self.vc_error = Some(error.to_string());
                                }
                            }
                            self.active_vc_snapshot_operation = None;
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        if self.active_vc_snapshot_operation == Some(operation.id()) {
                            self.active_vc_snapshot_operation = None;
                            self.vc_snapshot_status = Some(WorkspaceOperationStatus::Failed);
                            self.vc_error = Some(error.to_string());
                        }
                        finished.push(operation.id());
                        break;
                    }
                }
            }
        }
        self.vc_snapshot_operations
            .retain(|operation| !finished.contains(&operation.id()));
        if !self.vc_snapshot_operations.is_empty() {
            context.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn run_git_action(&mut self, request: GitActionRequest) {
        self.vc_error = None;
        let operation = StudioApplication::start_git_action(request);
        self.vc_action_operations.push(operation);
    }

    fn poll_git_actions(&mut self, context: &egui::Context) {
        let mut finished = Vec::new();
        let mut should_refresh = false;
        for operation in &mut self.vc_action_operations {
            loop {
                match operation.try_recv() {
                    Ok(Some(GitActionOperationEvent::Started { .. })) => {}
                    Ok(Some(GitActionOperationEvent::Finished {
                        operation_id,
                        result,
                    })) => {
                        finished.push(operation_id);
                        match result {
                            Ok(response) => match *response {
                                GitActionResponse::Message {
                                    text,
                                    refresh_snapshot,
                                } => {
                                    if let Some(text) = text {
                                        self.vc_message = Some(text);
                                    }
                                    should_refresh |= refresh_snapshot;
                                }
                                GitActionResponse::Diff { path, content } => {
                                    if self.vc_selected_path.as_deref() == Some(path.as_str()) {
                                        self.vc_diff = content;
                                    }
                                }
                            },
                            Err(ApplicationOperationError::Cancelled) => {}
                            Err(error) => {
                                self.vc_error = Some(error.to_string());
                            }
                        }
                    }
                    Ok(None) => break,
                    Err(error) => {
                        self.vc_error = Some(error.to_string());
                        finished.push(operation.id());
                        break;
                    }
                }
            }
        }
        self.vc_action_operations
            .retain(|operation| !finished.contains(&operation.id()));
        if should_refresh {
            self.inspect_workspace();
        }
        if !self.vc_action_operations.is_empty() {
            context.request_repaint_after(Duration::from_millis(33));
        }
    }

    fn top_bar(&mut self, root_ui: &mut egui::Ui) -> Vec<MenuAction> {
        let mut actions = Vec::new();
        egui::Panel::top("ide-menu-bar")
            .show(root_ui, |ui| actions = menu_bar::show(ui, self.english));
        egui::Panel::top("global-toolbar").show(root_ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("SpecWeave");
                ui.separator();
                ui.label(if self.english { "Search" } else { "Ricerca" });
                let response = ui.add_sized(
                    [360.0, 25.0],
                    egui::TextEdit::singleline(&mut self.query).id_salt("global-search"),
                );
                if self.global_search_focus {
                    response.request_focus();
                    self.global_search_focus = false;
                }
                if ui
                    .button(if self.english { "Search" } else { "Cerca" })
                    .clicked()
                    || (response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter)))
                {
                    self.run_search();
                }
                if self.active_search_operation.is_some()
                    && ui
                        .small_button(if self.english { "Cancel" } else { "Annulla" })
                        .clicked()
                {
                    self.cancel_search();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .button(if self.dark { "Light" } else { "Dark" })
                        .clicked()
                    {
                        self.dark = !self.dark;
                        ui.ctx().set_visuals(if self.dark {
                            egui::Visuals::dark()
                        } else {
                            egui::Visuals::light()
                        });
                    }
                    if ui.button(if self.english { "EN" } else { "IT" }).clicked() {
                        self.english = !self.english;
                    }
                });
            });
        });
        actions
    }
}

impl eframe::App for StudioApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let context = ui.ctx().clone();
        if context.input(|input| input.viewport().close_requested())
            && main_close_requires_confirmation(&self.state.editor_documents)
        {
            context.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.state.pending_main_close = true;
        }
        let zoom_in =
            context.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Plus));
        let zoom_out =
            context.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Minus));
        let zoom_reset =
            context.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Num0));
        let find =
            context.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::F));
        if zoom_in {
            self.handle_menu_action(MenuAction::ZoomIn);
        }
        if zoom_out {
            self.handle_menu_action(MenuAction::ZoomOut);
        }
        if zoom_reset {
            self.handle_menu_action(MenuAction::ZoomReset);
        }
        if find {
            match find_shortcut_target(self.state.editor_text_has_focus) {
                FindShortcutTarget::Editor => self.handle_menu_action(MenuAction::Find),
                FindShortcutTarget::Global => {
                    self.state.global_search_focus = true;
                    if !self.state.query.trim().is_empty() {
                        self.state.run_search();
                    }
                }
            }
        }
        context.set_zoom_factor(
            f32::from(self.state.settings.ui_scale_percent.clamp(100, 200)) / 100.0,
        );
        let theme = context.theme();
        let mut style = (*context.style_of(theme)).clone();
        let requested_font = self.state.settings.font_size.clamp(12, 32);
        let font_factor =
            f32::from(requested_font) / f32::from(self.state.font_size_applied.max(1));
        for font in style.text_styles.values_mut() {
            font.size *= font_factor;
        }
        self.state.font_size_applied = requested_font;
        style.visuals.override_text_color = if self.state.settings.high_contrast {
            Some(if self.state.dark {
                egui::Color32::WHITE
            } else {
                egui::Color32::BLACK
            })
        } else {
            None
        };
        if self.state.settings.large_controls {
            style.spacing.interact_size.y = style.spacing.interact_size.y.max(44.0);
            style.spacing.button_padding = style.spacing.button_padding.max(egui::vec2(12.0, 8.0));
        }
        if self.state.settings.high_contrast {
            style.visuals.selection.bg_fill = if self.state.dark {
                egui::Color32::from_rgb(0, 96, 192)
            } else {
                egui::Color32::from_rgb(0, 55, 150)
            };
            style.visuals.selection.stroke = egui::Stroke::new(
                2.0,
                if self.state.dark {
                    egui::Color32::WHITE
                } else {
                    egui::Color32::BLACK
                },
            );
        }
        context.set_style_of(theme, style);
        self.state.poll_scan(&context);
        self.state.poll_search(&context);
        self.state.poll_library(&context);
        self.state.poll_reader(&context);
        self.state.poll_workspace(&context);
        self.state.poll_git_actions(&context);
        self.state.poll_terminal(&context);
        let actions = self.state.top_bar(ui);
        for action in actions {
            self.handle_menu_action(action);
        }
        egui::Panel::bottom("studio-status").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.small(format!("Workspace: {}", self.state.settings.workspace_path));
                if let Some(workspace) = &self.state.workspace {
                    ui.separator();
                    ui.small(format!("{} · {}", workspace.branch, workspace.head_sha));
                }
                if let Some(index) = self
                    .state
                    .active_editor
                    .and_then(|index| self.state.editor_documents.get(index))
                {
                    ui.separator();
                    ui.small(format!(
                        "{} · UTF-8 · {}",
                        index.language,
                        index.line_ending_description()
                    ));
                }
                if let Some((line, column)) = self.state.editor_position {
                    ui.separator();
                    ui.small(format!("Ln {line}, Col {column}"));
                }
                if let Some(active) = self.state.scan_progress.as_ref() {
                    ui.separator();
                    ui.small(format!(
                        "Indexing {:?}: {}/{}",
                        active.phase, active.completed, active.total
                    ));
                }
            });
        });
        egui::Panel::bottom("activity-panel")
            .resizable(true)
            .default_size(30.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(if self.state.english {
                        "ACTIVITY"
                    } else {
                        "ATTIVITÀ"
                    });
                    if let Some(progress) = &self.state.scan_progress {
                        ui.label(format!(
                            "{:?}: {}/{} {}",
                            progress.phase,
                            progress.completed,
                            progress.total,
                            progress.relative_path
                        ));
                    } else if let Some(error) = &self.state.scan_error {
                        ui.colored_label(egui::Color32::LIGHT_RED, error);
                    } else {
                        ui.weak(if self.state.english {
                            "No active operations"
                        } else {
                            "Nessuna operazione attiva"
                        });
                    }
                    if ui
                        .small_button(if self.state.english {
                            "Details"
                        } else {
                            "Dettagli"
                        })
                        .clicked()
                    {
                        self.nav(Pane::Tasks);
                    }
                });
            });
        egui::Panel::left("navigation")
            .default_size(190.0)
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.heading("SpecWeave");
                ui.separator();
                if let Some(pane) = navigation::show(ui, self.state.english, |pane| {
                    self.dock.find_tab(&pane).is_some()
                }) {
                    self.nav(pane);
                }
            });
        egui::Panel::left("project-explorer")
            .resizable(true)
            .default_size(270.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(if self.state.english {
                        "PROJECT"
                    } else {
                        "PROGETTO"
                    });
                    if ui
                        .small_button("↻")
                        .on_hover_text(if self.state.english {
                            "Refresh tree"
                        } else {
                            "Aggiorna albero"
                        })
                        .clicked()
                    {
                        self.state.refresh_tree();
                    }
                });
                ui.add(
                    egui::TextEdit::singleline(&mut self.state.workspace_path_draft)
                        .desired_width(ui.available_width())
                        .hint_text(if self.state.english {
                            "Project folder"
                        } else {
                            "Cartella progetto"
                        }),
                );
                ui.horizontal(|ui| {
                    if ui
                        .small_button(if self.state.english { "Open" } else { "Apri" })
                        .clicked()
                    {
                        self.state.activate_workspace_root();
                    }
                    if ui
                        .small_button(if self.state.english {
                            "Browse…"
                        } else {
                            "Sfoglia…"
                        })
                        .clicked()
                        && let Some(root) = rfd::FileDialog::new().pick_folder()
                    {
                        self.state.workspace_path_draft = root.to_string_lossy().into_owned();
                        self.state.activate_workspace_root();
                    }
                });
                ui.weak(if self.state.workspace_tree.root().is_some() {
                    self.state.settings.workspace_path.as_str()
                } else {
                    "Progetto non selezionato"
                });
                let root = PathBuf::from(&self.state.settings.workspace_path);
                let excluded = configured_exclusions(&self.state.settings.excluded_directories);
                let extensions = configured_extensions(&self.state.settings.excluded_extensions);
                let service = StudioApplication::default();
                let (action, error) = self.state.workspace_tree.show(ui, |directory| {
                    let relative = directory.strip_prefix(&root).unwrap_or(directory);
                    service.explore_workspace(&root, relative, excluded.clone(), extensions.clone())
                });
                if let Some(error) = error {
                    self.state.workspace_error = Some(error);
                }
                if let Some(TreeAction::OpenFile(path)) = action {
                    self.state.open_editor_file(&path);
                }
                let expanded = self.state.workspace_tree.expanded_paths();
                let selected = self
                    .state
                    .workspace_tree
                    .selected()
                    .map(|path| path.to_string_lossy().into_owned());
                if self.state.settings.workspace_tree_expanded != expanded
                    || self.state.settings.workspace_tree_selected != selected
                {
                    self.state.settings.workspace_tree_expanded = expanded;
                    self.state.settings.workspace_tree_selected = selected;
                    self.state.save_settings();
                }
                if let Some(error) = &self.state.workspace_error {
                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                }
            });
        egui::CentralPanel::default().show(ui, |ui| {
            let StudioApp { dock, state } = self;
            let mut viewer = StudioTabViewer { state };
            DockArea::new(dock).show_inside(ui, &mut viewer);
        });
        if let Some(pane) = self.state.requested_pane.take() {
            self.nav(pane);
        }
        let layout = persisted_panes(&self.dock);
        if self.state.settings.dock_layout.as_ref() != Some(&layout) {
            self.state.settings.dock_layout = Some(layout);
            self.state.save_settings();
        }
        if let Ok(serialized) = serde_json::to_value(&self.dock)
            && self.state.settings.dock_state.as_ref()
                != Some(&normalize_dock_state(serialized.clone()))
        {
            self.state.settings.dock_state = Some(normalize_dock_state(serialized));
            self.state.save_settings();
        }
        if self.state.open_file_dialog {
            let mut open = true;
            let mut close_requested = false;
            let mut requested = None;
            egui::Window::new(if self.state.english {
                "Open workspace file"
            } else {
                "Apri file del workspace"
            })
            .open(&mut open)
            .show(ui.ctx(), |ui| {
                ui.label(if self.state.english {
                    "Enter a path relative to the selected workspace."
                } else {
                    "Inserisci un percorso relativo al workspace selezionato."
                });
                ui.text_edit_singleline(&mut self.state.open_file_path);
                if ui
                    .button(if self.state.english {
                        "Browse…"
                    } else {
                        "Sfoglia…"
                    })
                    .clicked()
                    && let Some(file) = rfd::FileDialog::new().pick_file()
                {
                    match (
                        PathBuf::from(&self.state.settings.workspace_path).canonicalize(),
                        file.canonicalize(),
                    ) {
                        (Ok(root), Ok(file)) => match file.strip_prefix(root) {
                            Ok(relative) => {
                                self.state.open_file_path = relative.to_string_lossy().into_owned()
                            }
                            Err(_) => {
                                self.state.editor_error = Some(
                                    "Selected file must be inside the current workspace.".into(),
                                )
                            }
                        },
                        _ => {
                            self.state.editor_error =
                                Some("Selected file or workspace path is invalid.".into())
                        }
                    }
                }
                if ui
                    .button(if self.state.english { "Open" } else { "Apri" })
                    .clicked()
                {
                    requested = Some(self.state.open_file_path.clone());
                    close_requested = true;
                }
            });
            self.state.open_file_dialog = open && !close_requested;
            if let Some(path) = requested {
                self.state.open_editor_file(Path::new(&path));
            }
        }
        if self.state.about_dialog {
            egui::Window::new("SpecWeave Studio")
                .open(&mut self.state.about_dialog)
                .show(ui.ctx(), |ui| {
                    ui.label("Native Rust local-first engineering workspace");
                    ui.label(env!("CARGO_PKG_VERSION"));
                });
        }
        if self.state.pending_main_close {
            let mut action = None;
            egui::Window::new(if self.state.english {
                "Unsaved editor documents"
            } else {
                "File non salvati"
            })
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label(if self.state.english {
                    "Save changes before closing the application?"
                } else {
                    "Salvare le modifiche prima di chiudere l'applicazione?"
                });
                ui.horizontal(|ui| {
                    if ui
                        .button(if self.state.english {
                            "Save all and close"
                        } else {
                            "Salva tutto e chiudi"
                        })
                        .clicked()
                    {
                        action = Some(true);
                    }
                    if ui
                        .button(if self.state.english {
                            "Discard and close"
                        } else {
                            "Scarta e chiudi"
                        })
                        .clicked()
                    {
                        action = Some(false);
                    }
                    if ui
                        .button(if self.state.english {
                            "Cancel"
                        } else {
                            "Annulla"
                        })
                        .clicked()
                    {
                        action = Some(false);
                        self.state.pending_main_close = false;
                    }
                });
            });
            if let Some(save) = action {
                if save {
                    let mut failure = None;
                    for document in self
                        .state
                        .editor_documents
                        .iter_mut()
                        .filter(|document| document.is_dirty())
                    {
                        if let Err(error) = document.save() {
                            failure = Some(error.to_string());
                            break;
                        }
                    }
                    if let Some(error) = failure {
                        self.state.editor_error = Some(error);
                        self.state.pending_main_close = false;
                    } else {
                        context.send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                } else if self.state.pending_main_close {
                    context.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
    }
}

struct StudioTabViewer<'a> {
    state: &'a mut StudioState,
}

impl TabViewer for StudioTabViewer<'_> {
    type Tab = Pane;

    fn id(&mut self, tab: &mut Self::Tab) -> egui::Id {
        egui::Id::unique(("functional-pane", *tab))
    }

    fn title(&mut self, tab: &mut Self::Tab) -> egui::WidgetText {
        tab.title(self.state.english).into()
    }

    fn ui(&mut self, ui: &mut egui::Ui, tab: &mut Self::Tab) {
        match tab {
            Pane::Dashboard => dashboard_panel::dashboard_panel(ui, self.state),
            Pane::Library => library_panel::library_panel(ui, self.state),
            Pane::Search => search_panel::search_panel(ui, self.state),
            Pane::Reader => reader_panel::reader_panel(ui, self.state),
            Pane::Archives => archives_panel::archives_panel(ui, self.state),
            Pane::Workspace => editor_panel::editor_panel(ui, self.state),
            Pane::Editor => editor_panel::editor_panel(ui, self.state),
            Pane::Tasks => tasks_panel::tasks_panel(ui, self.state),
            Pane::Settings => self.settings(ui),
            Pane::Sources => library_panel::library_panel(ui, self.state),
            Pane::VersionControl => vc_panel::version_control_panel(ui, self.state),
            Pane::Ai => ai_panel::ai_panel(ui, self.state),
            Pane::Terminal => terminal_panel::terminal_panel(ui, self.state),
        }
    }

    fn is_closeable(&self, _tab: &Self::Tab) -> bool {
        true
    }
}

fn read_log_tail(path: &Path, max_bytes: u64) -> Result<(String, bool), String> {
    let mut file = std::fs::File::open(path).map_err(|error| error.to_string())?;
    let size = file.metadata().map_err(|error| error.to_string())?.len();
    let offset = size.saturating_sub(max_bytes.max(1));
    file.seek(SeekFrom::Start(offset))
        .map_err(|error| error.to_string())?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if offset > 0
        && let Some(newline) = bytes.iter().position(|byte| *byte == b'\n')
    {
        bytes.drain(..=newline);
    }
    Ok((String::from_utf8_lossy(&bytes).into_owned(), offset > 0))
}

fn main_close_requires_confirmation(documents: &[EditorDocument]) -> bool {
    documents.iter().any(EditorDocument::is_dirty)
}

fn search_status_label(status: SearchOperationStatus, english: bool) -> &'static str {
    match (status, english) {
        (SearchOperationStatus::Queued, false) => "Ricerca in coda…",
        (SearchOperationStatus::Running, false) => "Ricerca in corso…",
        (SearchOperationStatus::Cancelling, false) => "Annullamento ricerca…",
        (SearchOperationStatus::Completed, false) => "Ricerca completata",
        (SearchOperationStatus::Cancelled, false) => "Ricerca annullata",
        (SearchOperationStatus::Failed, false) => "Ricerca non riuscita",
        (SearchOperationStatus::Queued, true) => "Search queued…",
        (SearchOperationStatus::Running, true) => "Searching…",
        (SearchOperationStatus::Cancelling, true) => "Cancelling search…",
        (SearchOperationStatus::Completed, true) => "Search complete",
        (SearchOperationStatus::Cancelled, true) => "Search cancelled",
        (SearchOperationStatus::Failed, true) => "Search failed",
    }
}

fn editor_tab_requires_confirmation(document: &EditorDocument) -> bool {
    document.is_dirty()
}

fn syntax_layouter(
    language: String,
    font_size: f32,
    current_line: Option<usize>,
) -> impl FnMut(&egui::Ui, &dyn egui::TextBuffer, f32) -> Arc<egui::Galley> {
    move |ui, buffer, wrap_width| {
        let text = buffer.as_str();
        let mut job = egui::text::LayoutJob::default();
        let normal = egui::TextFormat {
            font_id: egui::FontId::monospace(font_size),
            color: ui.visuals().text_color(),
            ..Default::default()
        };
        const MAX_HIGHLIGHT_BYTES: usize = 1_048_576;
        if text.len() <= MAX_HIGHLIGHT_BYTES {
            let syntaxes = editor_syntaxes();
            let themes = editor_themes();
            let syntax = syntaxes
                .find_syntax_by_extension(language.trim_start_matches('.'))
                .unwrap_or_else(|| syntaxes.find_syntax_plain_text());
            let theme_name = if ui.visuals().dark_mode {
                "base16-ocean.dark"
            } else {
                "base16-ocean.light"
            };
            if let Some(theme) = themes.themes.get(theme_name) {
                let mut highlighter = HighlightLines::new(syntax, theme);
                for (line_index, line) in LinesWithEndings::from(text).enumerate() {
                    match highlighter.highlight_line(line, syntaxes) {
                        Ok(spans) => {
                            for (style, fragment) in spans {
                                let mut format = normal.clone();
                                format.color = egui::Color32::from_rgba_unmultiplied(
                                    style.foreground.r,
                                    style.foreground.g,
                                    style.foreground.b,
                                    style.foreground.a,
                                );
                                format.background = if ui.visuals().dark_mode {
                                    egui::Color32::from_rgb(25, 27, 31)
                                } else {
                                    egui::Color32::from_rgb(250, 250, 250)
                                };
                                if current_line == Some(line_index + 1) {
                                    format.background = if ui.visuals().dark_mode {
                                        egui::Color32::from_gray(45)
                                    } else {
                                        egui::Color32::from_gray(238)
                                    };
                                }
                                format.italics = style
                                    .font_style
                                    .contains(syntect::highlighting::FontStyle::ITALIC);
                                format.underline = if style
                                    .font_style
                                    .contains(syntect::highlighting::FontStyle::UNDERLINE)
                                {
                                    egui::Stroke::new(1.0, format.color)
                                } else {
                                    egui::Stroke::NONE
                                };
                                format.font_id = if style
                                    .font_style
                                    .contains(syntect::highlighting::FontStyle::BOLD)
                                {
                                    egui::FontId::new(font_size, egui::FontFamily::Monospace)
                                } else {
                                    normal.font_id.clone()
                                };
                                job.append(fragment, 0.0, format);
                            }
                        }
                        Err(_) => job.append(line, 0.0, normal.clone()),
                    }
                }
            } else {
                job.append(text, 0.0, normal.clone());
            }
        } else {
            job.append(text, 0.0, normal.clone());
        }
        job.wrap.max_width = wrap_width;
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    }
}

fn editor_syntaxes() -> &'static SyntaxSet {
    static SYNTAXES: std::sync::OnceLock<SyntaxSet> = std::sync::OnceLock::new();
    SYNTAXES.get_or_init(|| {
        let mut builder = SyntaxSet::load_defaults_newlines().into_builder();
        let toml = r#"
name: TOML
file_extensions: [toml]
scope: source.toml
contexts:
  main:
    - match: '#.*$'
      scope: comment.line.number-sign
    - match: '"([^"\\]|\\.)*"|''[^'']*'''
      scope: string.quoted
    - match: '^[A-Za-z0-9_.-]+(?=\s*=)'
      scope: entity.name.tag
    - match: '\b(true|false|[0-9]+([._][0-9]+)*)\b'
      scope: constant.numeric
"#;
        let powershell = r#"
name: PowerShell
file_extensions: [ps1, psm1, psd1]
scope: source.powershell
contexts:
  main:
    - match: '#.*$'
      scope: comment.line.number-sign
    - match: '"([^"`]|``.)*"|''[^'']*'''
      scope: string.quoted
    - match: '\$[A-Za-z_][A-Za-z0-9_:]*'
      scope: variable.other
    - match: '\b(if|else|elseif|foreach|for|while|function|param|return|class|enum|try|catch|finally|throw|switch|begin|process|end)\b'
      scope: keyword.control
    - match: '\b[0-9]+\b'
      scope: constant.numeric
"#;
        for definition in [toml, powershell] {
            let syntax = SyntaxDefinition::load_from_str(definition, true, None).expect("bundled syntax definition is valid");
            builder.add(syntax);
        }
        builder.build()
    })
}

fn editor_themes() -> &'static ThemeSet {
    static THEMES: std::sync::OnceLock<ThemeSet> = std::sync::OnceLock::new();
    THEMES.get_or_init(ThemeSet::load_defaults)
}

fn path_setting(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add_sized([520.0, 26.0], egui::TextEdit::singleline(value));
    });
}

fn terminal_egui_color(color: TerminalColor, default: egui::Color32) -> egui::Color32 {
    match color {
        TerminalColor::Default => default,
        TerminalColor::Rgb(red, green, blue) => egui::Color32::from_rgb(red, green, blue),
        TerminalColor::Indexed(index) => {
            const BASIC: [egui::Color32; 16] = [
                egui::Color32::from_rgb(0, 0, 0),
                egui::Color32::from_rgb(205, 49, 49),
                egui::Color32::from_rgb(13, 188, 121),
                egui::Color32::from_rgb(229, 229, 16),
                egui::Color32::from_rgb(36, 114, 200),
                egui::Color32::from_rgb(188, 63, 188),
                egui::Color32::from_rgb(17, 168, 205),
                egui::Color32::from_rgb(229, 229, 229),
                egui::Color32::from_rgb(102, 102, 102),
                egui::Color32::from_rgb(241, 76, 76),
                egui::Color32::from_rgb(35, 209, 139),
                egui::Color32::from_rgb(245, 245, 67),
                egui::Color32::from_rgb(59, 142, 234),
                egui::Color32::from_rgb(214, 112, 214),
                egui::Color32::from_rgb(41, 184, 219),
                egui::Color32::from_rgb(255, 255, 255),
            ];
            match index {
                0..=15 => BASIC[usize::from(index)],
                16..=231 => {
                    let value = index - 16;
                    let component = |digit: u8| if digit == 0 { 0 } else { 55 + digit * 40 };
                    egui::Color32::from_rgb(
                        component(value / 36),
                        component((value / 6) % 6),
                        component(value % 6),
                    )
                }
                _ => {
                    let gray = 8 + (index.saturating_sub(232)) * 10;
                    egui::Color32::from_gray(gray)
                }
            }
        }
    }
}
