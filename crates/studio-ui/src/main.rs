use eframe::egui;
use egui_dock::{DockArea, DockState, TabViewer};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet, VecDeque},
    fs::OpenOptions,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::Arc,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
    time::{Duration, Instant},
};
use studio_app::{
    AcquisitionEvent, AcquisitionPolicy, AcquisitionProgress, AcquisitionReport, AcquisitionTask,
    CancellationToken, CatalogCandidate, CatalogDiscoveryEvent, CatalogDiscoveryPhase,
    CatalogDiscoveryTask, DEFAULT_MAX_TEXT_BYTES, IndexOperationReport, IndexProgress,
    InventorySummary, MetadataProvenance, OfficialSource, ScanConfig, SearchHit, SourceEvidence,
    SourceRegistrySnapshot, SourceResourceKind, SourceScope, SourceStatus, StudioApplication,
    WorkspaceStatus,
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
mod menu_bar;
mod navigation;
mod pdf_reader;
mod settings_panel;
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

fn catalog_status_label(status: studio_app::CatalogMatchStatus, english: bool) -> &'static str {
    match (status, english) {
        (studio_app::CatalogMatchStatus::RestrictedAccess, true) => {
            "Access denied / portal restriction"
        }
        (studio_app::CatalogMatchStatus::RestrictedAccess, false) => {
            "Accesso negato / restrizione del portale"
        }
        (studio_app::CatalogMatchStatus::SourceUnreachable, true) => "Catalog unreachable",
        (studio_app::CatalogMatchStatus::SourceUnreachable, false) => "Catalogo irraggiungibile",
        (studio_app::CatalogMatchStatus::UpToDate, true) => "Up to date",
        (studio_app::CatalogMatchStatus::UpToDate, false) => "Aggiornato",
        (studio_app::CatalogMatchStatus::UpdateAvailable, true) => "Update available",
        (studio_app::CatalogMatchStatus::UpdateAvailable, false) => "Aggiornamento disponibile",
        (studio_app::CatalogMatchStatus::Missing, true) => "Missing locally",
        (studio_app::CatalogMatchStatus::Missing, false) => "Assente localmente",
        (studio_app::CatalogMatchStatus::Duplicate, true) => "Duplicate candidate",
        (studio_app::CatalogMatchStatus::Duplicate, false) => "Candidato duplicato",
        (studio_app::CatalogMatchStatus::Partial, true) => "Partial / limited evidence",
        (studio_app::CatalogMatchStatus::Partial, false) => "Parziale / prove limitate",
        (studio_app::CatalogMatchStatus::Unverified, true) => "Unverified",
        (studio_app::CatalogMatchStatus::Unverified, false) => "Non verificato",
        (studio_app::CatalogMatchStatus::Unsupported, true) => "Unsupported response",
        (studio_app::CatalogMatchStatus::Unsupported, false) => "Risposta non supportata",
    }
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
    source_registry_path: String,
    #[serde(default = "default_catalog_registry_path")]
    catalog_registry_path: String,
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
    #[serde(default = "default_source_download_limit_mib")]
    source_download_limit_mib: u32,
    #[serde(default)]
    source_check_interval_hours: u16,
    #[serde(default)]
    ai_provider: studio_ai::ProviderConfig,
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
fn default_source_download_limit_mib() -> u32 {
    512
}
fn default_catalog_registry_path() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| path.parent().map(Path::to_path_buf))
        .unwrap_or_else(|| PathBuf::from("."))
        .join("config/official-catalogs.json")
        .to_string_lossy()
        .into_owned()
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
            source_registry_path: std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| PathBuf::from("."))
                .join("config/official-source-registry.json")
                .to_string_lossy()
                .into_owned(),
            catalog_registry_path: default_catalog_registry_path(),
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
            source_download_limit_mib: default_source_download_limit_mib(),
            source_check_interval_hours: 0,
            ai_provider: studio_ai::ProviderConfig::default(),
        }
    }
}

/// Keeps legacy catalog JSON out of the source/revision registry path. The original file is
/// retained; migration copies bytes only when the destination does not already exist.
fn migrate_legacy_registry_path(settings: &mut UserSettings) -> Result<(), String> {
    let source_path = PathBuf::from(&settings.source_registry_path);
    let catalog_path = PathBuf::from(&settings.catalog_registry_path);
    if same_registry_path(&source_path, &catalog_path) {
        return Err(format!(
            "Source and catalog registries resolve to the same file ({}); persistence is paused to protect existing data.",
            source_path.display()
        ));
    }
    if source_path.as_os_str().is_empty() || !source_path.exists() {
        return Ok(());
    }
    let bytes = std::fs::read(&source_path).map_err(|error| {
        format!(
            "Cannot inspect legacy registry {}: {error}",
            source_path.display()
        )
    })?;
    let value: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
        format!(
            "Legacy registry {} is not valid JSON and was preserved: {error}",
            source_path.display()
        )
    })?;
    if value.get("catalogs").is_some() {
        if source_path == catalog_path {
            return Err(format!(
                "Source and catalog registries resolve to the same file: {}",
                source_path.display()
            ));
        }
        if catalog_path.exists() {
            let existing = std::fs::read(&catalog_path).map_err(|error| {
                format!(
                    "Cannot inspect existing catalog registry {}: {error}",
                    catalog_path.display()
                )
            })?;
            if existing == bytes {
                settings.source_registry_path = source_path
                    .parent()
                    .unwrap_or_else(|| Path::new("."))
                    .join("official-source-registry.json")
                    .to_string_lossy()
                    .into_owned();
                return Ok(());
            }
            settings.source_registry_path = source_path
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join("official-source-registry.json")
                .to_string_lossy()
                .into_owned();
            return Err(format!(
                "Legacy catalog registry {} was preserved. Existing catalog registry {} differs and was not overwritten; source data now uses {}.",
                source_path.display(),
                catalog_path.display(),
                settings.source_registry_path
            ));
        }
        copy_registry_atomically(&source_path, &catalog_path, &bytes)?;
        let source_root = source_path.parent().unwrap_or_else(|| Path::new("."));
        settings.source_registry_path = source_root
            .join("official-source-registry.json")
            .to_string_lossy()
            .into_owned();
    }
    Ok(())
}

fn copy_registry_atomically(source: &Path, destination: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = destination
        .parent()
        .ok_or("Catalog registry has no parent")?;
    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    if destination.exists() {
        return Err(format!(
            "Destination already exists and was not overwritten: {}",
            destination.display()
        ));
    }
    let file_name = destination
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let temp = parent.join(format!(".{file_name}.migration-{}.tmp", std::process::id()));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)
        .map_err(|error| {
            format!(
                "Cannot create migration temp for {}: {error}",
                destination.display()
            )
        })?;
    if let Err(error) = file.write_all(bytes).and_then(|_| file.sync_all()) {
        drop(file);
        let _ = std::fs::remove_file(&temp);
        return Err(format!(
            "Cannot persist migration temp for {}: {error}",
            destination.display()
        ));
    }
    drop(file);
    let copied = match std::fs::read(&temp) {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = std::fs::remove_file(&temp);
            return Err(error.to_string());
        }
    };
    if copied != bytes {
        let _ = std::fs::remove_file(&temp);
        return Err(format!(
            "Migration hash/byte validation failed for {}; source {} is preserved.",
            destination.display(),
            source.display()
        ));
    }
    if destination.exists() {
        let _ = std::fs::remove_file(&temp);
        return Err(format!(
            "Destination appeared during migration and was not overwritten: {}",
            destination.display()
        ));
    }
    std::fs::rename(&temp, destination).map_err(|error| {
        let _ = std::fs::remove_file(&temp);
        format!(
            "Atomic migration rename failed for {}: {error}; source {} is preserved.",
            destination.display(),
            source.display()
        )
    })
}

fn same_registry_path(left: &Path, right: &Path) -> bool {
    let left = std::fs::canonicalize(left).unwrap_or_else(|_| left.to_path_buf());
    let right = std::fs::canonicalize(right).unwrap_or_else(|_| right.to_path_buf());
    #[cfg(windows)]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(windows))]
    {
        left == right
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SourceDocumentFilter {
    #[default]
    All,
    Missing,
    UpdatesAvailable,
    Problems,
    Unverified,
    PresentAndUpdated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum SourceDocumentSort {
    #[default]
    CategoryProducerTitle,
    ProducerTitle,
    UpdatesFirst,
    RecentlyChecked,
}

#[derive(Debug, Clone)]
struct SourceDocumentSummary {
    local_present: bool,
    identity_match_available: bool,
    has_update: bool,
    has_problem: bool,
    unverified: bool,
    present_and_updated: bool,
    local_presence_label: &'static str,
    indexing_label: &'static str,
    local_revision_label: String,
    integrity_label: String,
    remote_revision_label: String,
    update_label: String,
}

struct SourceRegistryView {
    snapshot: SourceRegistrySnapshot,
    summaries: Vec<SourceDocumentSummary>,
    local_lookup_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SourceRegistryViewKey {
    registry_path: PathBuf,
    database_path: PathBuf,
    library_path: PathBuf,
}

struct SourceRegistryViewCache {
    key: SourceRegistryViewKey,
    result: Result<Arc<SourceRegistryView>, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SourceFilterKey {
    producer: String,
    category: String,
    query: String,
    status: SourceDocumentFilter,
    sort: SourceDocumentSort,
}

struct SourceFilteredRows {
    key: SourceFilterKey,
    group_indices: Arc<[usize]>,
    source_ids: Arc<[String]>,
    library_source_ids: Arc<[String]>,
}

struct StudioApp {
    state: StudioState,
    dock: DockState<Pane>,
}

struct StudioState {
    english: bool,
    dark: bool,
    settings: UserSettings,
    application: Option<StudioApplication>,
    database_summary: Option<InventorySummary>,
    database_error: Option<String>,
    query: String,
    results: Vec<SearchHit>,
    selected: Option<SearchHit>,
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
    source_id: String,
    source_producer: String,
    source_category: String,
    source_architecture: String,
    source_family: String,
    source_version: String,
    source_expected_format: String,
    source_expected_sha256: String,
    source_auto_update_authorized: bool,
    source_publication_url: String,
    source_download_url: String,
    source_document_id: String,
    source_revision: String,
    source_publication_date: String,
    source_license: String,
    source_restrictions: String,
    source_scope: SourceScope,
    source_candidate_path: String,
    source_message: Option<String>,
    source_operation: Option<AcquisitionTask>,
    source_monitor: Option<AcquisitionTask>,
    source_monitor_due: Option<Instant>,
    source_monitor_interval_hours: u16,
    source_progress: Option<AcquisitionProgress>,
    source_report: Option<AcquisitionReport>,
    source_operation_error: Option<String>,
    source_registry_view: Option<SourceRegistryViewCache>,
    source_filtered_rows: Option<SourceFilteredRows>,
    source_catalog_id: String,
    source_filter_producer: String,
    source_filter_category: String,
    source_filter_status: SourceDocumentFilter,
    source_sort_order: SourceDocumentSort,
    source_search: String,
    source_page: usize,
    source_check_selected: BTreeSet<String>,
    catalog_candidates: Vec<CatalogCandidate>,
    catalog_selected: BTreeMap<String, bool>,
    catalog_discovery_task: Option<CatalogDiscoveryTask>,
    catalog_discovery_message: Option<String>,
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
    terminal_session_shells: BTreeMap<TerminalSessionId, String>,
    terminal_rename: Option<TerminalSessionId>,
    terminal_rename_buffer: String,
    terminal_input: String,
    terminal_history: Vec<String>,
    terminal_history_index: Option<usize>,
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
                application: None,
                database_summary: None,
                database_error: None,
                query: String::new(),
                results: Vec::new(),
                selected: None,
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
                source_id: String::new(),
                source_producer: String::new(),
                source_category: String::new(),
                source_architecture: String::new(),
                source_family: String::new(),
                source_version: String::new(),
                source_expected_format: String::new(),
                source_expected_sha256: String::new(),
                source_auto_update_authorized: false,
                source_publication_url: String::new(),
                source_download_url: String::new(),
                source_document_id: String::new(),
                source_revision: String::new(),
                source_publication_date: String::new(),
                source_license: String::new(),
                source_restrictions: String::new(),
                source_scope: SourceScope::Library,
                source_candidate_path: String::new(),
                source_message: None,
                source_operation: None,
                source_monitor: None,
                source_monitor_due: None,
                source_monitor_interval_hours: 0,
                source_progress: None,
                source_report: None,
                source_operation_error: None,
                source_registry_view: None,
                source_filtered_rows: None,
                source_catalog_id: "intel-cpu".into(),
                source_filter_producer: "__all__".into(),
                source_filter_category: "__all__".into(),
                source_filter_status: SourceDocumentFilter::All,
                source_sort_order: SourceDocumentSort::CategoryProducerTitle,
                source_search: String::new(),
                source_page: 0,
                source_check_selected: BTreeSet::new(),
                catalog_candidates: Vec::new(),
                catalog_selected: BTreeMap::new(),
                catalog_discovery_task: None,
                catalog_discovery_message: None,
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
                terminal_input: String::new(),
                terminal_history: Vec::new(),
                terminal_history_index: None,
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
            self.dock = dock;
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
                if !unique.contains(pane) {
                    unique.push(*pane);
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
            MenuAction::OpenWorkspace => self.nav(Pane::Workspace),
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
                    if self.state.editor_documents[index].is_dirty() {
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
    if let Some(path) = dock.find_tab(&pane) {
        let _ = dock.set_active_tab(path);
    } else {
        dock.push_to_focused_leaf(pane);
    }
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

fn nonempty_option(value: &str) -> Option<String> {
    let value = value.trim();
    (!value.is_empty()).then(|| value.to_owned())
}

fn source_monitor_due(now: Instant, interval_hours: u16) -> Option<Instant> {
    (interval_hours > 0).then(|| now + Duration::from_secs(u64::from(interval_hours) * 60 * 60))
}

fn normalize_terminal_session_name(id: TerminalSessionId, value: &str) -> String {
    let value = value.trim();
    if value.is_empty() {
        format!("Session {id}")
    } else {
        value.chars().take(64).collect()
    }
}

fn existing_editor_tab_index(documents: &[EditorDocument], relative: &Path) -> Option<usize> {
    documents
        .iter()
        .position(|document| document.relative_path == relative)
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
    fn ensure_source_registry_view(&mut self, force: bool) {
        let key = SourceRegistryViewKey {
            registry_path: PathBuf::from(&self.settings.source_registry_path),
            database_path: PathBuf::from(&self.settings.database_path),
            library_path: PathBuf::from(&self.settings.library_root),
        };
        let is_current = self
            .source_registry_view
            .as_ref()
            .is_some_and(|cached| cached.key == key);
        if !force && is_current {
            return;
        }
        self.source_filtered_rows = None;
        let view = StudioApplication::source_registry_snapshot(&key.registry_path)
            .map_err(|error| error.to_string())
            .map(|snapshot| {
                let local_lookup = self.application.as_ref().map(|application| {
                    application.local_documents_for_source_groups(&snapshot.groups)
                });
                let (indexed, available, error) = match local_lookup {
                    Some(Ok(documents)) => (documents, true, None),
                    Some(Err(error)) => (Vec::new(), false, Some(error.to_string())),
                    None => (Vec::new(), false, Some("database is not connected".into())),
                };
                let matches = studio_app::match_registered_local_documents_by_group(
                    &snapshot.groups,
                    &indexed,
                );
                let index_by_id = indexed
                    .iter()
                    .enumerate()
                    .map(|(index, document)| (document.id.as_str(), index))
                    .collect::<BTreeMap<_, _>>();
                let local_document_indices = matches
                    .into_iter()
                    .map(|(identity, documents)| {
                        let indices = documents
                            .iter()
                            .filter_map(|document| index_by_id.get(document.id.as_str()).copied())
                            .collect::<Vec<_>>();
                        (identity, indices)
                    })
                    .collect::<BTreeMap<_, _>>();
                let library_root = key.library_path.clone();
                let summaries = snapshot
                    .groups
                    .iter()
                    .map(|group| {
                        let local_matches = local_document_indices
                            .get(&group.identity)
                            .into_iter()
                            .flatten()
                            .filter_map(|index| indexed.get(*index))
                            .collect::<Vec<_>>();
                        source_document_summary(group, &local_matches, &library_root, available)
                    })
                    .collect();
                Arc::new(SourceRegistryView {
                    snapshot,
                    summaries,
                    local_lookup_error: error,
                })
            });
        self.source_registry_view = Some(SourceRegistryViewCache { key, result: view });
    }

    fn invalidate_source_registry_view(&mut self) {
        self.source_registry_view = None;
        self.source_filtered_rows = None;
    }

    fn selected_source_can_download(&self, source_id: &str) -> bool {
        self.source_registry_view
            .as_ref()
            .and_then(|cached| cached.result.as_ref().ok())
            .is_some_and(|snapshot| {
                snapshot
                    .snapshot
                    .sources
                    .iter()
                    .find(|source| source.id == source_id)
                    .is_some_and(OfficialSource::can_download)
            })
    }

    fn source_acquisition_policy(&self) -> AcquisitionPolicy {
        let mut policy = AcquisitionPolicy::default();
        policy.max_download_bytes =
            u64::from(self.settings.source_download_limit_mib.clamp(1, 2048)) * 1024 * 1024;
        policy.max_traffic_bytes = policy.max_download_bytes.saturating_mul(2);
        policy.max_index_bytes = self.settings.max_text_bytes;
        policy
    }

    fn stop_source_monitor(&mut self) {
        if let Some(monitor) = self.source_monitor.take() {
            monitor.cancel();
            let hours = self.settings.source_check_interval_hours;
            self.source_monitor_due = source_monitor_due(Instant::now(), hours);
        }
    }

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
                self.terminal_session_shells.insert(id, shell.name.clone());
                self.terminal_status.insert(id, "Starting…".into());
                self.terminal_last_sizes.remove(&id);
                self.terminal_scrollback_offset = 0;
                self.terminal_error = None;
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
                            .is_some_and(|shell| shell == "Windows PowerShell");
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
        if let Some(index) = existing_editor_tab_index(&self.editor_documents, relative) {
            self.active_editor = Some(index);
            self.requested_pane = Some(Pane::Editor);
            return;
        }
        let candidate = PathBuf::from(&self.settings.workspace_path).join(relative);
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
                    self.settings.source_registry_path =
                        if settings.source_registry_path.trim().is_empty() {
                            UserSettings::default().source_registry_path
                        } else {
                            settings.source_registry_path
                        };
                    self.settings.catalog_registry_path =
                        if settings.catalog_registry_path.trim().is_empty() {
                            default_catalog_registry_path()
                        } else {
                            settings.catalog_registry_path
                        };
                    if let Err(error) = migrate_legacy_registry_path(&mut self.settings) {
                        self.settings_message = Some(error);
                    }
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
                    self.settings.source_download_limit_mib =
                        settings.source_download_limit_mib.clamp(1, 2048);
                    self.settings.source_check_interval_hours =
                        settings.source_check_interval_hours.min(24 * 30);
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
        if let Some(cancellation) = &self.scan_cancel {
            cancellation.cancel();
        }
        self.application = None;
        self.invalidate_source_registry_view();
        self.database_summary = None;
        self.results.clear();
        self.selected = None;
        self.scan_report = None;
        self.database_error = None;
        match StudioApplication::connect(&self.settings.database_path) {
            Ok(application) => match application.statistics() {
                Ok(summary) => {
                    self.database_summary = Some(summary);
                    self.application = Some(application);
                }
                Err(error) => self.database_error = Some(error.to_string()),
            },
            Err(error) => self.database_error = Some(error.to_string()),
        }
    }

    fn run_search(&mut self) {
        let Some(application) = &self.application else {
            self.results.clear();
            self.selected = None;
            self.database_error = Some("Nessun database Studio connesso".into());
            return;
        };
        match application.search_all(&self.query, 100) {
            Ok(results) => {
                self.results = results;
                self.database_error = None;
            }
            Err(error) => self.database_error = Some(error.to_string()),
        }
    }

    fn inspect_workspace(&mut self) {
        match StudioApplication::default().workspace_status(&self.settings.workspace_path) {
            Ok(status) => {
                self.workspace = Some(status);
                self.workspace_error = None;
            }
            Err(error) => self.workspace_error = Some(error.to_string()),
        }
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
                        if report.is_ok() {
                            self.invalidate_source_registry_view();
                        }
                        match report {
                            Ok(report) => self.scan_report = Some(report),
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

    fn poll_source_operation(&mut self, context: &egui::Context) {
        let Some(operation) = &self.source_operation else {
            return;
        };
        let mut events = Vec::new();
        while let Ok(event) = operation.try_recv() {
            events.push(event);
        }
        for event in events {
            match event {
                AcquisitionEvent::Progress(progress) => {
                    self.source_progress = Some(progress);
                    context.request_repaint();
                }
                AcquisitionEvent::Verification(verification) => {
                    self.source_message = Some(format!(
                        "{}: {:?}, HTTP {}. {}",
                        verification.source_id,
                        verification.status,
                        verification.http_status,
                        verification.detail
                    ));
                    context.request_repaint();
                }
                AcquisitionEvent::Completed(result) => {
                    match result {
                        Ok(report) => {
                            self.source_message = Some(report.detail.clone());
                            self.source_report = Some(report);
                            self.source_operation_error = None;
                        }
                        Err(error) => {
                            self.source_operation_error = Some(error);
                            self.source_report = None;
                        }
                    }
                    self.source_operation = None;
                    self.source_progress = None;
                    self.invalidate_source_registry_view();
                    context.request_repaint();
                }
            }
        }
        if self
            .source_operation
            .as_ref()
            .is_some_and(|operation| !operation.is_finished())
        {
            context.request_repaint_after(Duration::from_millis(50));
        }
    }

    fn poll_catalog_discovery(&mut self, context: &egui::Context) {
        let Some(task) = &self.catalog_discovery_task else {
            return;
        };
        let mut events = Vec::new();
        loop {
            match task.try_recv() {
                Ok(event) => events.push(event),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    events.push(CatalogDiscoveryEvent::Completed(Err(
                        "catalog discovery worker stopped unexpectedly".into(),
                    )));
                    break;
                }
            }
        }
        let mut completed = false;
        for event in events {
            match event {
                CatalogDiscoveryEvent::Progress(phase) => {
                    if !task.is_cancelled() {
                        self.catalog_discovery_message = Some(match phase {
                            CatalogDiscoveryPhase::LoadingLocalIndex => {
                                "Lettura dell’indice locale…".into()
                            }
                            CatalogDiscoveryPhase::FetchingCatalog => {
                                "Consultazione del catalogo…".into()
                            }
                            CatalogDiscoveryPhase::RecordingCandidates => {
                                "Registrazione dei candidati…".into()
                            }
                        });
                    }
                }
                CatalogDiscoveryEvent::Completed(Ok(report)) => {
                    self.catalog_discovery_message = Some(format!(
                        "{}: {}; {} candidate(s). {}",
                        report.catalog_id,
                        catalog_status_label(report.status, self.english),
                        report.candidates,
                        report.detail
                    ));
                    if let Ok(candidates) = StudioApplication::discovered_catalog_candidates(
                        &self.settings.catalog_registry_path,
                    ) {
                        self.catalog_candidates = candidates;
                    }
                    completed = true;
                }
                CatalogDiscoveryEvent::Completed(Err(error)) => {
                    self.catalog_discovery_message =
                        Some(format!("Discovery non completata: {error}"));
                    completed = true;
                }
            }
        }
        if completed {
            self.catalog_discovery_task = None;
            context.request_repaint();
        } else if task.is_finished() {
            self.catalog_discovery_message =
                Some("Catalog discovery worker finished without a completion event.".into());
            self.catalog_discovery_task = None;
            context.request_repaint();
        } else {
            context.request_repaint_after(Duration::from_millis(100));
        }
    }

    fn sync_source_monitor(&mut self, context: &egui::Context) {
        let hours = self.settings.source_check_interval_hours;
        if self.source_monitor_interval_hours != hours {
            self.stop_source_monitor();
            self.source_monitor_interval_hours = hours;
            self.source_monitor_due = source_monitor_due(Instant::now(), hours);
        }
        if hours == 0 || self.source_operation.is_some() {
            self.stop_source_monitor();
            return;
        }
        if self.source_monitor.is_none() {
            let now = Instant::now();
            let due = *self
                .source_monitor_due
                .get_or_insert_with(|| now + Duration::from_secs(u64::from(hours) * 60 * 60));
            if now < due {
                context.request_repaint_after(Duration::from_secs(60));
                return;
            }
            self.source_monitor_due = None;
            let root = std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| PathBuf::from("."));
            self.source_monitor = Some(StudioApplication::start_official_source_monitor(
                PathBuf::from(&self.settings.source_registry_path),
                PathBuf::from(&self.settings.library_root),
                root.join("data/downloads/staging"),
                PathBuf::from(&self.settings.database_path),
                Duration::from_secs(u64::from(hours) * 60 * 60),
                self.source_acquisition_policy(),
            ));
        }
        if let Some(monitor) = &self.source_monitor {
            let mut events = Vec::new();
            loop {
                match monitor.try_recv() {
                    Ok(event) => events.push(event),
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        self.source_monitor = None;
                        self.source_monitor_due =
                            Some(Instant::now() + Duration::from_secs(u64::from(hours) * 60 * 60));
                        break;
                    }
                }
            }
            for event in events {
                match event {
                    AcquisitionEvent::Verification(verification) => {
                        self.invalidate_source_registry_view();
                        self.source_message = Some(format!(
                            "Scheduled check {}: {:?}. {}",
                            verification.source_id, verification.status, verification.detail
                        ));
                    }
                    AcquisitionEvent::Progress(progress) => {
                        self.source_progress = Some(progress);
                    }
                    AcquisitionEvent::Completed(_) => {
                        self.invalidate_source_registry_view();
                        self.source_monitor = None;
                        self.source_monitor_due =
                            Some(Instant::now() + Duration::from_secs(u64::from(hours) * 60 * 60));
                    }
                }
            }
            context.request_repaint_after(Duration::from_secs(1));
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
        self.state.poll_source_operation(&context);
        self.state.poll_catalog_discovery(&context);
        self.state.sync_source_monitor(&context);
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
                ui.weak(if self.state.workspace_tree.root().is_some() {
                    self.state.settings.workspace_path.as_str()
                } else {
                    "Workspace non selezionato"
                });
                let root = PathBuf::from(&self.state.settings.workspace_path);
                if !self.state.settings.workspace_path.trim().is_empty() {
                    self.state.choose_workspace_root();
                }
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
            Pane::Dashboard => self.dashboard(ui),
            Pane::Library => self.library(ui),
            Pane::Search => self.search(ui),
            Pane::Reader => self.reader(ui),
            Pane::Archives => self.archives(ui),
            Pane::Workspace => self.workspace(ui),
            Pane::Editor => self.editor(ui),
            Pane::Tasks => self.tasks(ui),
            Pane::Settings => self.settings(ui),
            Pane::Sources => self.sources(ui),
            Pane::VersionControl => self.version_control(ui),
            Pane::Ai => ai_panel::ai_panel(ui, self.state),
            Pane::Terminal => self.terminal_panel(ui),
        }
    }

    fn is_closeable(&self, _tab: &Self::Tab) -> bool {
        true
    }
}

impl StudioTabViewer<'_> {
    fn dashboard(&mut self, ui: &mut egui::Ui) {
        let app = &mut self.state;
        ui.heading(if app.english {
            "Library status"
        } else {
            "Stato della biblioteca"
        });
        if let Some(summary) = &app.database_summary {
            ui.horizontal_wrapped(|ui| {
                metric(
                    ui,
                    if app.english {
                        "Documents"
                    } else {
                        "Documenti"
                    },
                    summary.records.to_string(),
                );
                metric(
                    ui,
                    if app.english {
                        "Technical sources"
                    } else {
                        "Fonti tecniche"
                    },
                    summary.technical_sources.to_string(),
                );
                metric(
                    ui,
                    if app.english { "Pages" } else { "Pagine" },
                    summary.pages.to_string(),
                );
                metric(ui, "Chunks", summary.chunks.to_string());
            });
            ui.label(format!("SQLite {} - read-only", summary.sqlite_version));
            for source in &summary.source_types {
                ui.label(format!(
                    "{}: {} - {} bytes",
                    source.source_type, source.count, source.bytes
                ));
            }
        } else {
            ui.label(if app.english {
                "Connect a Studio database to load live metrics."
            } else {
                "Collega un database Studio per caricare metriche reali."
            });
        }
        if let Some(error) = &app.database_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
    }

    fn library(&mut self, ui: &mut egui::Ui) {
        ui.heading(if self.state.english {
            "Documents"
        } else {
            "Documenti"
        });
        ui.label(format!("Root: {}", self.state.settings.library_root));
        let Some(application) = &self.state.application else {
            ui.label("Database non connesso");
            return;
        };
        let documents_result = application.documents(500, 0);
        match documents_result {
            Ok(documents) => {
                let mut open_document_id = None;
                egui::ScrollArea::both().show(ui, |ui| {
                    egui::Grid::new("library-table")
                        .striped(true)
                        .show(ui, |ui| {
                            for header in [
                                "Titolo",
                                "Ente",
                                "Revisione",
                                "Percorso",
                                "SHA256",
                                "Byte",
                                "Stato",
                            ] {
                                ui.strong(header);
                            }
                            ui.end_row();
                            for document in documents {
                                let title = format!("{}  ·  {}", document.title, document.path);
                                let response = ui.selectable_label(false, title);
                                if response.clicked() {
                                    open_document_id = Some(document.id.clone());
                                }
                                ui.end_row();
                                for value in [
                                    document.producer,
                                    document.revision.unwrap_or_else(|| "UNKNOWN".into()),
                                    document.path,
                                    document.sha256.unwrap_or_else(|| "UNKNOWN".into()),
                                    document
                                        .size_bytes
                                        .map_or_else(|| "0".into(), |value| value.to_string()),
                                    document.status.unwrap_or_else(|| "UNKNOWN".into()),
                                ] {
                                    ui.label(value);
                                }
                                ui.end_row();
                            }
                        });
                });
                if let Some(document_id) = open_document_id {
                    match self
                        .state
                        .application
                        .as_ref()
                        .map(|app| app.first_document_reference(&document_id))
                    {
                        Some(Ok(Some(hit))) => self.state.open_search_hit(&hit),
                        Some(Ok(None)) => self.state.database_error = Some(
                            "Il documento non ha riferimenti indicizzati nella revisione corrente."
                                .into(),
                        ),
                        Some(Err(error)) => self.state.database_error = Some(error.to_string()),
                        None => self.state.database_error = Some("Database non connesso".into()),
                    }
                }
            }
            Err(error) => {
                ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
            }
        }
    }

    fn search(&mut self, ui: &mut egui::Ui) {
        ui.heading(if self.state.english {
            "Knowledge search"
        } else {
            "Ricerca nella knowledge base"
        });
        ui.horizontal(|ui| {
            ui.add_sized(
                [420.0, 26.0],
                egui::TextEdit::singleline(&mut self.state.query),
            );
            if ui
                .button(if self.state.english {
                    "Search"
                } else {
                    "Cerca"
                })
                .clicked()
            {
                self.state.run_search();
            }
        });
        egui::ScrollArea::vertical().show(ui, |ui| {
            for hit in self.state.results.clone() {
                let label = format!(
                    "[{}] {}  |  {}  |  {}",
                    hit.source_type, hit.title, hit.locator, hit.stable_label
                );
                let response = ui.selectable_label(
                    self.state
                        .selected
                        .as_ref()
                        .is_some_and(|item| item.stable_label == hit.stable_label),
                    label,
                );
                if response.clicked() {
                    self.state.open_search_hit(&hit);
                    self.state.selected = Some(hit);
                }
            }
        });
        if let Some(selected) = &self.state.selected {
            ui.label(format!(
                "{}  [{}]",
                selected.snippet,
                selected.sha256.as_deref().unwrap_or("UNKNOWN")
            ));
        }
        if let Some(error) = &self.state.database_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
    }

    fn reader(&mut self, ui: &mut egui::Ui) {
        ui.heading(if self.state.english {
            "Reference reader"
        } else {
            "Lettore dei riferimenti"
        });
        let Some(hit) = self.state.selected.clone() else {
            ui.label(if self.state.english {
                "Select a search result to inspect its source reference."
            } else {
                "Seleziona un risultato per consultare il riferimento."
            });
            return;
        };
        if hit.path.to_ascii_lowercase().ends_with(".pdf") && ui.ui_contains_pointer() {
            let (control, scroll) =
                ui.input(|input| (input.modifiers.ctrl, input.smooth_scroll_delta.y));
            if control && scroll.abs() > f32::EPSILON {
                self.state.pdf_zoom =
                    (self.state.pdf_zoom * if scroll > 0.0 { 1.1 } else { 0.9 }).clamp(0.5, 4.0);
                self.state.pdf_fit_width = false;
                self.state.pdf_fit_page = false;
                self.state.settings.pdf_zoom = self.state.pdf_zoom;
                self.state.save_settings();
            }
        }
        if let Some(renderer) = &self.state.pdf_renderer {
            loop {
                match renderer.try_recv() {
                    Ok(RenderEvent::Page(page))
                        if self.state.pdf_active_request == Some(page.request_id) =>
                    {
                        if page.height > 0 {
                            self.state.pdf_page_aspect_ratio =
                                page.width as f32 / page.height as f32;
                        }
                        let image = egui::ColorImage::from_rgba_unmultiplied(
                            [page.width, page.height],
                            &page.rgba,
                        );
                        let texture =
                            ui.ctx()
                                .load_texture("pdf-page", image, egui::TextureOptions::LINEAR);
                        self.state.pdf_page_count = Some(page.page_count);
                        if let Some(key) = self.state.pdf_pending_key.take().filter(|key| {
                            key.path == page.path
                                && key.sha256 == page.expected_sha256
                                && key.page == page.page
                        }) {
                            self.state.pdf_cache.push_front(PdfTexture {
                                key,
                                page_count: page.page_count,
                                texture,
                            });
                            self.state.pdf_cache.truncate(2);
                        }
                        self.state.pdf_active_request = None;
                        self.state.pdf_error = None;
                    }
                    Ok(RenderEvent::Outline(outline))
                        if self.state.pdf_outline_pending.as_ref().is_some_and(
                            |(id, path, sha)| {
                                *id == outline.request_id
                                    && *path == outline.path
                                    && *sha == outline.sha256
                            },
                        ) =>
                    {
                        self.state.pdf_page_count = Some(outline.page_count);
                        self.state.pdf_outline = outline.entries;
                        self.state.pdf_outline_key = Some((outline.path, outline.sha256));
                        self.state.pdf_outline_pending = None;
                        self.state.pdf_outline_error = None;
                    }
                    Ok(RenderEvent::Error(error))
                        if self.state.pdf_active_request == Some(error.request_id) =>
                    {
                        self.state.pdf_error = Some(error.message);
                        self.state.pdf_active_request = None;
                        self.state.pdf_pending_key = None;
                    }
                    Ok(RenderEvent::Error(error))
                        if self
                            .state
                            .pdf_outline_pending
                            .as_ref()
                            .is_some_and(|(id, _, _)| *id == error.request_id) =>
                    {
                        self.state.pdf_outline_error = Some(error.message);
                        self.state.pdf_outline_pending = None;
                    }
                    Ok(_) => {}
                    Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                }
            }
        }
        ui.label(format!(
            "{} - {}",
            hit.title,
            hit.revision.as_deref().unwrap_or("UNKNOWN")
        ));
        ui.monospace(format!(
            "{} - SHA256 {}",
            hit.path,
            hit.sha256.as_deref().unwrap_or("UNKNOWN")
        ));
        ui.monospace(format!("Label: {}", hit.stable_label));
        if hit.source_type == "SOURCE_CODE"
            && ui
                .button(if self.state.english {
                    "Open source in editor"
                } else {
                    "Apri sorgente nell'editor"
                })
                .clicked()
        {
            self.state.open_search_hit(&hit);
        }
        let resolved = self.state.application.as_ref().map(|application| {
            let result = application.resolve_label(&hit.stable_label);
            let path = result
                .as_ref()
                .ok()
                .and_then(|document| document.as_ref())
                .and_then(|document| {
                    application
                        .resolve_source_path(
                            &document.metadata.id,
                            Path::new(&self.state.settings.library_root),
                        )
                        .ok()
                        .flatten()
                });
            (result, path)
        });
        if let Some((result, source_path)) = resolved {
            match result {
                Ok(Some(document)) => {
                    ui.label(format!("{} - {:?}", document.locator, document.pages));
                    if hit.path.to_ascii_lowercase().ends_with(".pdf") {
                        if let Some(path) = source_path
                            .as_ref()
                            .and_then(|path| path.canonicalize().ok())
                        {
                            let sha = hit.sha256.clone().unwrap_or_default();
                            let outline_key = (path.clone(), sha.clone());
                            if self.state.pdf_outline_key.as_ref() != Some(&outline_key)
                                && self.state.pdf_outline_pending.as_ref().is_none_or(
                                    |(_, pending_path, pending_sha)| {
                                        pending_path != &path || pending_sha != &sha
                                    },
                                )
                            {
                                if self.state.pdf_renderer.is_none() {
                                    self.state.pdf_renderer = Some(PdfRenderService::start(
                                        PathBuf::from(&self.state.settings.pdfium_path),
                                    ));
                                }
                                self.state.pdf_request_id =
                                    self.state.pdf_request_id.wrapping_add(1);
                                let request_id = self.state.pdf_request_id;
                                self.state.pdf_outline_request_id = request_id;
                                if let Some(renderer) = &self.state.pdf_renderer {
                                    match renderer.request_outline(
                                        request_id,
                                        path.clone(),
                                        sha.clone(),
                                    ) {
                                        Ok(()) => {
                                            self.state.pdf_outline_pending =
                                                Some((request_id, path.clone(), sha.clone()));
                                            self.state.pdf_outline_error = None;
                                        }
                                        Err(error) => self.state.pdf_outline_error = Some(error),
                                    }
                                }
                            }
                            if self.state.pdf_outline_key.as_ref() == Some(&outline_key) {
                                ui.collapsing("Document outline", |ui| {
                                    if self.state.pdf_outline.is_empty() {
                                        ui.weak("This PDF has no navigable native bookmarks.");
                                    }
                                    for entry in self.state.pdf_outline.clone() {
                                        ui.horizontal(|ui| {
                                            ui.add_space((entry.depth.min(12) * 14) as f32);
                                            let label = entry.title;
                                            if let Some(page) = entry.page {
                                                if ui
                                                    .button(format!("{label}  ·  p. {page}"))
                                                    .clicked()
                                                {
                                                    self.state.pdf_page = page;
                                                    self.state
                                                        .settings
                                                        .pdf_last_pages
                                                        .insert(hit.document_id.clone(), page);
                                                    self.state.save_settings();
                                                }
                                            } else {
                                                ui.label(label);
                                            }
                                        });
                                    }
                                });
                            } else if let Some(error) = &self.state.pdf_outline_error {
                                ui.colored_label(egui::Color32::LIGHT_RED, error);
                            } else {
                                ui.weak("Loading PDF bookmarks…");
                            }
                        }
                        let mut page_changed = false;
                        let initial_zoom = self.state.pdf_zoom;
                        ui.horizontal(|ui| {
                            if ui.button("◀").clicked() {
                                self.state.pdf_page = self.state.pdf_page.saturating_sub(1).max(1);
                                page_changed = true;
                            }
                            let mut page = self.state.pdf_page;
                            ui.add(
                                egui::DragValue::new(&mut page)
                                    .range(1..=self.state.pdf_page_count.unwrap_or(u32::MAX)),
                            );
                            if page != self.state.pdf_page {
                                self.state.pdf_page = page
                                    .max(1)
                                    .min(self.state.pdf_page_count.unwrap_or(u32::MAX));
                                page_changed = true;
                            }
                            ui.label(format!(
                                "Page {} / {}",
                                self.state.pdf_page,
                                self.state
                                    .pdf_page_count
                                    .map_or_else(|| "—".to_owned(), |count| count.to_string())
                            ));
                            if ui.button("▶").clicked() {
                                self.state.pdf_page = self
                                    .state
                                    .pdf_page
                                    .saturating_add(1)
                                    .min(self.state.pdf_page_count.unwrap_or(u32::MAX));
                                page_changed = true;
                            }
                            if ui.button("−").clicked() {
                                self.state.pdf_zoom = (self.state.pdf_zoom / 1.15).clamp(0.5, 4.0);
                                self.state.pdf_fit_width = false;
                                self.state.pdf_fit_page = false;
                            }
                            if ui.button("+").clicked() {
                                self.state.pdf_zoom = (self.state.pdf_zoom * 1.15).clamp(0.5, 4.0);
                                self.state.pdf_fit_width = false;
                                self.state.pdf_fit_page = false;
                            }
                            let mut zoom_percent = (self.state.pdf_zoom * 100.0).round() as u16;
                            if ui
                                .add(
                                    egui::DragValue::new(&mut zoom_percent)
                                        .range(50..=400)
                                        .suffix("%"),
                                )
                                .changed()
                            {
                                self.state.pdf_zoom = f32::from(zoom_percent) / 100.0;
                                self.state.pdf_fit_width = false;
                                self.state.pdf_fit_page = false;
                            }
                            egui::ComboBox::from_id_salt("pdf-zoom-presets")
                                .selected_text("Preset")
                                .show_ui(ui, |ui| {
                                    for percent in PDF_ZOOM_PRESETS {
                                        if ui.button(format!("{percent}%")).clicked() {
                                            self.state.pdf_zoom = f32::from(percent) / 100.0;
                                            self.state.pdf_fit_width = false;
                                            self.state.pdf_fit_page = false;
                                        }
                                    }
                                });
                            if ui
                                .button(if self.state.english {
                                    "Fit width"
                                } else {
                                    "Adatta larghezza"
                                })
                                .clicked()
                            {
                                self.state.pdf_fit_width = true;
                                self.state.pdf_fit_page = false;
                            }
                            if ui.button("Fit page").clicked() {
                                self.state.pdf_fit_page = true;
                                self.state.pdf_fit_width = false;
                            }
                            if ui.button("Fullscreen").clicked() {
                                self.state.pdf_fullscreen = !self.state.pdf_fullscreen;
                                ui.ctx()
                                    .send_viewport_cmd(egui::ViewportCommand::Fullscreen(
                                        self.state.pdf_fullscreen,
                                    ));
                            }
                            ui.checkbox(
                                &mut self.state.pdf_show_indexed_text,
                                if self.state.english {
                                    "Indexed text"
                                } else {
                                    "Testo indicizzato"
                                },
                            );
                        });
                        if page_changed {
                            self.state
                                .settings
                                .pdf_last_pages
                                .insert(hit.document_id.clone(), self.state.pdf_page);
                            self.state.save_settings();
                        }
                        self.state.settings.pdf_zoom = self.state.pdf_zoom;
                        if (self.state.pdf_zoom - initial_zoom).abs() > f32::EPSILON {
                            self.state.save_settings();
                        }
                        if !self.state.pdf_show_indexed_text {
                            let absolute = source_path
                                .as_ref()
                                .and_then(|path| path.canonicalize().ok());
                            if let Some(path) = absolute {
                                let pixels_per_point = ui.ctx().pixels_per_point().max(1.0);
                                let logical_width = if self.state.pdf_fit_width {
                                    ui.available_width().max(320.0)
                                } else if self.state.pdf_fit_page {
                                    (ui.available_height().max(320.0)
                                        * self.state.pdf_page_aspect_ratio)
                                        .min(ui.available_width().max(320.0))
                                } else {
                                    900.0 * self.state.pdf_zoom
                                };
                                let width = pdf_render_width(logical_width, pixels_per_point);
                                let key = PdfCacheKey {
                                    path: path.clone(),
                                    sha256: hit.sha256.clone().unwrap_or_default(),
                                    page: self.state.pdf_page,
                                    width,
                                };
                                let cached = self.state.pdf_cache.iter().position(|item| {
                                    item.key.path == key.path
                                        && item.key.sha256 == key.sha256
                                        && item.key.page == key.page
                                        && item.key.width == key.width
                                });
                                if cached.is_none()
                                    && self.state.pdf_pending_key.as_ref().is_none_or(|pending| {
                                        pending.path != key.path
                                            || pending.page != key.page
                                            || pending.width != key.width
                                            || pending.sha256 != key.sha256
                                    })
                                {
                                    if self.state.pdf_renderer.is_none() {
                                        self.state.pdf_renderer = Some(PdfRenderService::start(
                                            PathBuf::from(&self.state.settings.pdfium_path),
                                        ));
                                    }
                                    self.state.pdf_request_id =
                                        self.state.pdf_request_id.wrapping_add(1);
                                    if let Some(renderer) = &self.state.pdf_renderer {
                                        match renderer.request_page(
                                            self.state.pdf_request_id,
                                            path,
                                            key.sha256.clone(),
                                            key.page,
                                            key.width,
                                        ) {
                                            Ok(()) => {
                                                self.state.pdf_active_request =
                                                    Some(self.state.pdf_request_id);
                                                self.state.pdf_pending_key = Some(key);
                                                self.state.pdf_error = None;
                                            }
                                            Err(error) => self.state.pdf_error = Some(error),
                                        }
                                    }
                                }
                                if let Some(index) = cached {
                                    let item = &self.state.pdf_cache[index];
                                    self.state.pdf_page_count = Some(item.page_count);
                                    ui.image(&item.texture);
                                } else if let Some(error) = &self.state.pdf_error {
                                    ui.colored_label(egui::Color32::LIGHT_RED, error);
                                } else {
                                    ui.spinner();
                                }
                            } else {
                                ui.weak(if self.state.english {
                                    "PDF source is unavailable in this library root."
                                } else {
                                    "PDF non presente nella biblioteca selezionata."
                                });
                            }
                        }
                    }
                    if !hit.path.to_ascii_lowercase().ends_with(".pdf")
                        || self.state.pdf_show_indexed_text
                    {
                        egui::ScrollArea::both().show(ui, |ui| {
                            ui.label(
                                egui::RichText::new(document.excerpt)
                                    .size(f32::from(self.state.settings.reader_font_size)),
                            );
                        });
                    }
                }
                Ok(None) => {
                    ui.label("Riferimento persistente non risolto nel database.");
                }
                Err(error) => {
                    ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
                }
            }
        }
        if ui
            .button(if self.state.english {
                "Copy persistent label"
            } else {
                "Copia label persistente"
            })
            .clicked()
        {
            ui.ctx().copy_text(hit.stable_label.clone());
        }
    }

    fn archives(&mut self, ui: &mut egui::Ui) {
        ui.heading(if self.state.english {
            "Archive and repository explorer"
        } else {
            "Archivi e repository"
        });
        ui.label(if self.state.english { "ZIP entries are inspected in memory with path and expansion limits. Nested archives and binary members remain unextracted." } else { "Le voci ZIP sono ispezionate in memoria con limiti di percorso ed espansione. Archivi annidati e file binari non vengono estratti." });
        if let Some(application) = &self.state.application {
            match application.archives() {
                Ok(archives) => {
                    for archive in archives {
                        ui.label(format!(
                            "{}: {} files, {} bytes",
                            archive.format, archive.documents, archive.bytes
                        ));
                    }
                }
                Err(error) => {
                    ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
                }
            }
        }
        ui.weak("Git repositories are inspected separately from archive snapshots; ZIP metadata is not treated as Git history.");
    }

    fn workspace(&mut self, ui: &mut egui::Ui) {
        ui.heading(if self.state.english {
            "Local workspace"
        } else {
            "Workspace locale"
        });
        ui.label(if self.state.english {
            "Local folder"
        } else {
            "Cartella locale"
        });
        ui.horizontal(|ui| {
            ui.add_sized(
                [520.0, 26.0],
                egui::TextEdit::singleline(&mut self.state.settings.workspace_path),
            );
            if ui
                .button(if self.state.english { "Load" } else { "Carica" })
                .clicked()
            {
                self.state.choose_workspace_root();
                self.state.refresh_tree();
                self.state.inspect_workspace();
                self.state.save_settings();
            }
            if ui
                .button(if self.state.english {
                    "Refresh tree"
                } else {
                    "Aggiorna albero"
                })
                .clicked()
            {
                self.state.refresh_tree();
            }
            if ui
                .button(if self.state.english {
                    "Inspect Git"
                } else {
                    "Verifica Git"
                })
                .clicked()
            {
                self.state.inspect_workspace();
            }
            if ui
                .button(if self.state.english {
                    "Index sources"
                } else {
                    "Indicizza sorgenti"
                })
                .clicked()
            {
                self.state.start_workspace_index();
            }
        });
        ui.weak(if self.state.english {
            "Local path and Git remote URL are distinct values."
        } else {
            "Il percorso locale e l'URL remoto Git sono valori distinti."
        });
        if let Some(error) = &self.state.workspace_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if let Some(workspace) = &self.state.workspace {
            ui.monospace(format!(
                "{}\nbranch {} · HEAD {}\norigin {}",
                workspace.root,
                workspace.branch,
                workspace.head_sha,
                workspace.origin.as_deref().unwrap_or("UNKNOWN")
            ));
            for path in &workspace.modified {
                ui.label(format!("Modified: {path}"));
            }
            for path in &workspace.staged {
                ui.label(format!("Staged: {path}"));
            }
            for path in &workspace.untracked {
                ui.label(format!("Untracked: {path}"));
            }
        }
        ui.separator();
        ui.heading(if self.state.english {
            "Open editor files"
        } else {
            "File aperti nell’editor"
        });
        if self.state.editor_documents.is_empty() {
            ui.weak(if self.state.english {
                "Open a file from the project explorer to add an editor tab."
            } else {
                "Apri un file dall’esplora risorse per aggiungere una scheda editor."
            });
        } else {
            let mut selected = None;
            for (index, document) in self.state.editor_documents.iter().enumerate() {
                let mut label = document.relative_path.display().to_string();
                if document.is_dirty() {
                    label.push_str(" ●");
                }
                if ui
                    .selectable_label(self.state.active_editor == Some(index), label)
                    .clicked()
                {
                    selected = Some(index);
                }
            }
            if let Some(index) = selected {
                self.state.active_editor = Some(index);
                self.state.requested_pane = Some(Pane::Editor);
            }
        }
    }

    fn terminal_panel(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.strong(if self.state.english {
                "TERMINAL"
            } else {
                "TERMINALE"
            });
            egui::ComboBox::from_id_salt("terminal-shell")
                .selected_text(
                    self.state
                        .terminal_shells
                        .get(self.state.terminal_shell_index)
                        .map_or("No shell found", |shell| shell.name.as_str()),
                )
                .show_ui(ui, |ui| {
                    for (index, shell) in self.state.terminal_shells.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.state.terminal_shell_index,
                            index,
                            &shell.name,
                        )
                        .on_hover_text(shell.executable.display().to_string());
                    }
                });
            if ui
                .add_enabled(
                    !self.state.terminal_shells.is_empty(),
                    egui::Button::new(if self.state.english {
                        "New session"
                    } else {
                        "Nuova sessione"
                    }),
                )
                .clicked()
            {
                self.state.start_terminal();
            }
        });
        if cfg!(windows)
            && !self
                .state
                .terminal_shells
                .iter()
                .any(|shell| shell.name == "PowerShell 7 (pwsh)")
        {
            ui.weak(if self.state.english {
                "PowerShell 7 (pwsh) is not installed or not on PATH. Windows PowerShell and Command Prompt remain available."
            } else {
                "PowerShell 7 (pwsh) non è installato o non è nel PATH. Windows PowerShell e Prompt dei comandi restano disponibili."
            });
        }
        if let Some(error) = &self.state.terminal_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        let session_ids = self.state.terminal_manager.session_ids();
        if !session_ids.is_empty() {
            ui.horizontal(|ui| {
                for id in session_ids.iter().copied() {
                    let status = self
                        .state
                        .terminal_status
                        .get(&id)
                        .map_or("Starting…", String::as_str);
                    let mut rename_to = None;
                    let mut request_rename = false;
                    if self.state.terminal_rename == Some(id) {
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut self.state.terminal_rename_buffer)
                                .desired_width(130.0)
                                .id_salt(("terminal-session-name", id)),
                        );
                        if response.lost_focus()
                            && ui.input(|input| input.key_pressed(egui::Key::Enter))
                        {
                            rename_to = Some(normalize_terminal_session_name(
                                id,
                                &self.state.terminal_rename_buffer,
                            ));
                        }
                    } else {
                        let name = self
                            .state
                            .terminal_names
                            .get(&id)
                            .map(String::as_str)
                            .unwrap_or("Terminal");
                        if ui
                            .selectable_label(
                                self.state.terminal_selected == Some(id),
                                format!("{name} · {status}"),
                            )
                            .clicked()
                        {
                            self.state.terminal_selected = Some(id);
                            self.state.terminal_scrollback_offset = 0;
                        }
                        request_rename = ui
                            .small_button(if self.state.english {
                                "Rename"
                            } else {
                                "Rinomina"
                            })
                            .on_hover_text(if self.state.english {
                                "Rename terminal session"
                            } else {
                                "Rinomina sessione terminale"
                            })
                            .clicked();
                    }
                    if let Some(name) = rename_to {
                        self.state.terminal_names.insert(id, name);
                        self.state.terminal_rename = None;
                        self.state.terminal_rename_buffer.clear();
                    } else if request_rename {
                        self.state.terminal_rename = Some(id);
                        self.state.terminal_rename_buffer = self
                            .state
                            .terminal_names
                            .get(&id)
                            .cloned()
                            .unwrap_or_else(|| format!("Session {id}"));
                    }
                    if ui
                        .small_button("×")
                        .on_hover_text("Close session")
                        .clicked()
                    {
                        self.state.terminal_manager.close_session(id);
                        self.state.terminal_status.remove(&id);
                        self.state.terminal_names.remove(&id);
                        self.state.terminal_session_shells.remove(&id);
                        self.state.terminal_last_sizes.remove(&id);
                        if self.state.terminal_rename == Some(id) {
                            self.state.terminal_rename = None;
                            self.state.terminal_rename_buffer.clear();
                        }
                        if self.state.terminal_selected == Some(id) {
                            self.state.terminal_selected =
                                self.state.terminal_manager.session_ids().last().copied();
                        }
                    }
                }
            });
        }
        let Some(id) = self.state.terminal_selected else {
            ui.weak(if self.state.english {
                "Select a shell and start an interactive PTY session."
            } else {
                "Scegli una shell e avvia una sessione PTY interattiva."
            });
            return;
        };
        let Some(mut snapshot) = self.state.terminal_manager.snapshot(id) else {
            ui.weak("Terminal session is no longer available.");
            return;
        };
        ui.horizontal(|ui| {
            if ui.small_button("↑ Scrollback").clicked() {
                self.state.terminal_scrollback_offset = self
                    .state
                    .terminal_scrollback_offset
                    .saturating_add(1)
                    .min(snapshot.scrollback_rows);
                let _ = self
                    .state
                    .terminal_manager
                    .set_scrollback(id, self.state.terminal_scrollback_offset);
            }
            if ui.small_button("Live").clicked() {
                self.state.terminal_scrollback_offset = 0;
                let _ = self.state.terminal_manager.set_scrollback(id, 0);
            }
            if ui
                .small_button(if self.state.english {
                    "Copy output"
                } else {
                    "Copia output"
                })
                .clicked()
            {
                ui.ctx().copy_text(snapshot.plain_text());
            }
            ui.label(format!(
                "{}×{} · scrollback {}/{}",
                snapshot.columns,
                snapshot.rows,
                snapshot.scrollback_offset,
                snapshot.scrollback_rows
            ));
            if ui
                .add(
                    egui::Slider::new(&mut self.state.settings.terminal_font_size, 10..=30).text(
                        if self.state.english {
                            "Font"
                        } else {
                            "Carattere"
                        },
                    ),
                )
                .changed()
            {
                self.state.save_settings();
            }
            if ui
                .small_button("Ctrl+C")
                .on_hover_text(if self.state.english {
                    "Interrupt the foreground command"
                } else {
                    "Interrompi il comando in primo piano"
                })
                .clicked()
                && let Err(error) = self.state.terminal_manager.send_interrupt(id)
            {
                self.state.terminal_error = Some(error);
            }
        });
        let offset = self
            .state
            .terminal_scrollback_offset
            .min(snapshot.scrollback_rows);
        if offset != snapshot.scrollback_offset {
            self.state.terminal_scrollback_offset = offset;
            let _ = self.state.terminal_manager.set_scrollback(id, offset);
            if let Some(updated) = self.state.terminal_manager.snapshot(id) {
                snapshot = updated;
            }
        }
        let font_size = f32::from(self.state.settings.terminal_font_size.clamp(10, 30));
        let available = ui.available_size();
        let scale = ui.ctx().pixels_per_point().max(1.0);
        let size = TerminalSize {
            columns: (available.x / (font_size * 0.62))
                .floor()
                .clamp(20.0, 500.0) as u16,
            rows: (available.y / (font_size * 1.35)).floor().clamp(5.0, 200.0) as u16,
            pixel_width: (font_size * 0.62 * scale).round() as u16,
            pixel_height: (font_size * 1.35 * scale).round() as u16,
        };
        if self.state.terminal_last_sizes.get(&id) != Some(&size) {
            match self.state.terminal_manager.resize(id, size) {
                Ok(()) => {
                    self.state.terminal_last_sizes.insert(id, size);
                }
                Err(error) => self.state.terminal_error = Some(error),
            }
        }
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .max_height(ui.available_height().max(40.0))
            .show(ui, |ui| {
                for (row_index, row) in snapshot.cells.iter().enumerate() {
                    let mut job = egui::text::LayoutJob::default();
                    for (column_index, cell) in row.iter().enumerate() {
                        let cursor = self.state.terminal_scrollback_offset == 0
                            && row_index == usize::from(snapshot.cursor_row)
                            && column_index == usize::from(snapshot.cursor_column);
                        let mut foreground =
                            terminal_egui_color(cell.foreground, ui.visuals().text_color());
                        let mut background =
                            terminal_egui_color(cell.background, egui::Color32::TRANSPARENT);
                        if cell.inverse ^ cursor {
                            std::mem::swap(&mut foreground, &mut background);
                        }
                        if cell.dim {
                            foreground = foreground.gamma_multiply(0.65);
                        }
                        let format = egui::TextFormat {
                            font_id: egui::FontId::monospace(font_size),
                            color: foreground,
                            background,
                            italics: cell.italic,
                            underline: if cell.underline {
                                egui::Stroke::new(1.0, foreground)
                            } else {
                                egui::Stroke::NONE
                            },
                            ..Default::default()
                        };
                        job.append(&cell.text, 0.0, format);
                    }
                    ui.label(job);
                }
            });
        ui.horizontal(|ui| {
            let input = ui.add(
                egui::TextEdit::singleline(&mut self.state.terminal_input)
                    .font(egui::FontId::monospace(font_size))
                    .desired_width(ui.available_width() - 150.0)
                    .id_salt(("terminal-input", id))
                    .hint_text(if self.state.english {
                        "Type input; Enter sends it to the shell"
                    } else {
                        "Scrivi e premi Invio per inviare alla shell"
                    }),
            );
            let submit =
                input.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter));
            if ui
                .button(if self.state.english { "Send" } else { "Invia" })
                .clicked()
                || submit
            {
                let command = std::mem::take(&mut self.state.terminal_input);
                if !command.is_empty() {
                    self.state.terminal_history.push(command.clone());
                    if self.state.terminal_history.len() > 200 {
                        self.state.terminal_history.remove(0);
                    }
                }
                let mut bytes = command.into_bytes();
                bytes.push(b'\r');
                if let Err(error) = self.state.terminal_manager.send_input(id, bytes) {
                    self.state.terminal_error = Some(error);
                }
                self.state.terminal_history_index = None;
            }
            if ui.small_button("↑ history").clicked() && !self.state.terminal_history.is_empty() {
                let index = self
                    .state
                    .terminal_history_index
                    .unwrap_or(self.state.terminal_history.len())
                    .saturating_sub(1);
                self.state.terminal_history_index = Some(index);
                self.state.terminal_input = self.state.terminal_history[index].clone();
            }
        });
    }

    fn version_control(&mut self, ui: &mut egui::Ui) {
        let task_event = self
            .state
            .vc_remote_task
            .as_ref()
            .and_then(|task| task.try_recv().ok());
        let mut refresh_after_task = false;
        match task_event {
            Some(GitTaskEvent::Started { message }) => {
                self.state.vc_message = Some(message);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
            }
            Some(GitTaskEvent::Completed(result)) => {
                self.state.vc_remote_task = None;
                match result {
                    Ok(message) => {
                        self.state.vc_message = Some(if message.trim().is_empty() {
                            "Git operation completed.".into()
                        } else {
                            message
                        });
                        if let Some(destination) = self.state.vc_clone_pending_destination.take() {
                            self.state.settings.workspace_path = destination;
                            self.state.choose_workspace_root();
                            self.state.inspect_workspace();
                            self.state.save_settings();
                        }
                        refresh_after_task = true;
                    }
                    Err(error) => {
                        self.state.vc_error = Some(error);
                        self.state.vc_clone_pending_destination = None;
                    }
                }
            }
            Some(GitTaskEvent::Cancelled) => {
                self.state.vc_remote_task = None;
                self.state.vc_clone_pending_destination = None;
                self.state.vc_message = Some("Git operation cancelled.".into());
            }
            Some(GitTaskEvent::TimedOut) => {
                self.state.vc_remote_task = None;
                self.state.vc_clone_pending_destination = None;
                self.state.vc_error = Some("Git operation timed out.".into());
            }
            None if self.state.vc_remote_task.is_some() => {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(50));
            }
            None => {}
        }
        ui.heading(if self.state.english {
            "Version control"
        } else {
            "Controllo versione"
        });
        ui.collapsing(
            if self.state.english {
                "Clone repository"
            } else {
                "Clona repository"
            },
            |ui| {
                ui.text_edit_singleline(&mut self.state.vc_clone_url);
                ui.text_edit_singleline(&mut self.state.vc_clone_destination);
                if ui
                    .button(if self.state.english { "Clone" } else { "Clona" })
                    .clicked()
                    && self.state.vc_remote_task.is_none()
                {
                    match GitRemoteTask::start_clone(
                        self.state.vc_clone_url.clone(),
                        PathBuf::from(&self.state.vc_clone_destination),
                        std::time::Duration::from_secs(600),
                    ) {
                        Ok(task) => {
                            self.state.vc_clone_pending_destination =
                                Some(self.state.vc_clone_destination.clone());
                            self.state.vc_remote_task = Some(task);
                            self.state.vc_error = None;
                        }
                        Err(error) => self.state.vc_error = Some(error.to_string()),
                    }
                }
            },
        );
        let root = PathBuf::from(&self.state.settings.workspace_path);
        if self.state.settings.workspace_path.trim().is_empty() {
            ui.label(if self.state.english {
                "Select a local workspace first."
            } else {
                "Seleziona prima un workspace locale."
            });
            return;
        }
        ui.monospace(root.display().to_string());
        if let Ok(repo) = StudioApplication::open_git_repository(&root)
            && let Ok(remotes) = repo.remotes()
        {
            ui.label("Remotes");
            for remote in remotes {
                ui.monospace(format!(
                    "{}  fetch {}  push {}",
                    remote.name, remote.fetch_url, remote.push_url
                ));
            }
        }
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.state.vc_remote_name);
            ui.text_edit_singleline(&mut self.state.vc_remote_url);
            if ui
                .button(if self.state.english {
                    "Add remote"
                } else {
                    "Aggiungi remote"
                })
                .clicked()
                && let Ok(repo) = StudioApplication::open_git_repository(&root)
            {
                match repo.add_remote(&self.state.vc_remote_name, &self.state.vc_remote_url) {
                    Ok(_) => self.state.vc_message = Some("Remote added.".into()),
                    Err(error) => self.state.vc_error = Some(error.to_string()),
                }
            }
        });
        let mut refresh = false;
        ui.horizontal(|ui| {
            if ui
                .button(if self.state.english {
                    "Refresh"
                } else {
                    "Aggiorna"
                })
                .clicked()
            {
                refresh = true;
            }
            if ui.button("Fetch origin").clicked() && self.state.vc_remote_task.is_none() {
                refresh = true;
                self.start_git_remote_task(
                    &root,
                    GitRemoteAction::Fetch {
                        remote: "origin".into(),
                    },
                );
            }
            if ui.button("Pull origin").clicked() && self.state.vc_remote_task.is_none() {
                refresh = true;
                let branch = self
                    .state
                    .workspace
                    .as_ref()
                    .map(|w| w.branch.clone())
                    .unwrap_or_default();
                self.start_git_remote_task(
                    &root,
                    GitRemoteAction::Pull {
                        remote: "origin".into(),
                        branch,
                    },
                );
            }
            if ui.button("Push origin").clicked() && self.state.vc_remote_task.is_none() {
                refresh = true;
                let branch = self
                    .state
                    .workspace
                    .as_ref()
                    .map(|w| w.branch.clone())
                    .unwrap_or_default();
                self.start_git_remote_task(
                    &root,
                    GitRemoteAction::Push {
                        remote: "origin".into(),
                        branch,
                    },
                );
            }
        });
        if refresh || refresh_after_task {
            match StudioApplication::open_git_repository(&root) {
                Ok(repo) => {
                    self.state.vc_branches = repo.branches().unwrap_or_default();
                    self.state.vc_changes = repo.changes().unwrap_or_default();
                    self.state.vc_error = None;
                    self.state.inspect_workspace();
                }
                Err(error) => self.state.vc_error = Some(error.to_string()),
            }
        }
        if let Some(error) = &self.state.vc_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if let Some(message) = &self.state.vc_message {
            ui.label(message);
        }
        if self.state.vc_remote_task.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Remote Git operation in progress…");
                if ui.button("Cancel").clicked()
                    && let Some(task) = &self.state.vc_remote_task
                {
                    task.cancel();
                }
            });
        }
        ui.horizontal(|ui| {
            let current = self
                .state
                .workspace
                .as_ref()
                .map(|w| w.branch.as_str())
                .unwrap_or("(unknown)");
            ui.label(format!("Branch: {current}"));
            egui::ComboBox::from_id_salt("git-branches")
                .selected_text("Switch branch")
                .show_ui(ui, |ui| {
                    for branch in self.state.vc_branches.clone() {
                        if ui.selectable_label(branch.current, &branch.name).clicked()
                            && let Ok(repo) = StudioApplication::open_git_repository(&root)
                        {
                            match repo.switch_branch(&branch.name) {
                                Ok(_) => {
                                    self.state.inspect_workspace();
                                    self.state.vc_changes = repo.changes().unwrap_or_default();
                                }
                                Err(error) => self.state.vc_error = Some(error.to_string()),
                            }
                        }
                    }
                });
        });
        ui.horizontal(|ui| {
            ui.text_edit_singleline(&mut self.state.vc_new_branch);
            if ui
                .button(if self.state.english {
                    "Create branch"
                } else {
                    "Crea branch"
                })
                .clicked()
                && let Ok(repo) = StudioApplication::open_git_repository(&root)
            {
                match repo.create_branch(&self.state.vc_new_branch) {
                    Ok(_) => {
                        self.state.inspect_workspace();
                        self.state.vc_branches = repo.branches().unwrap_or_default();
                    }
                    Err(error) => self.state.vc_error = Some(error.to_string()),
                }
            }
        });
        ui.separator();
        ui.label("Changes (select a path, then stage/unstage or inspect its diff)");
        for change in self.state.vc_changes.clone() {
            let selected = self.state.vc_selected_path.as_deref() == Some(&change.path);
            if ui
                .selectable_label(
                    selected,
                    format!(
                        "{}{} {}{}",
                        change.index_status,
                        change.worktree_status,
                        change.path,
                        if change.conflicted { "  CONFLICT" } else { "" }
                    ),
                )
                .clicked()
            {
                self.state.vc_selected_path = Some(change.path.clone());
                if let Ok(repo) = StudioApplication::open_git_repository(&root) {
                    self.state.vc_diff = repo
                        .diff(Path::new(&change.path), false)
                        .unwrap_or_default();
                }
            }
        }
        ui.horizontal(|ui| {
            let selected = self.state.vc_selected_path.clone();
            if ui.button("Stage selected").clicked()
                && let Some(path) = &selected
                && let Ok(repo) = StudioApplication::open_git_repository(&root)
            {
                if let Err(error) = repo.stage(&[PathBuf::from(path)]) {
                    self.state.vc_error = Some(error.to_string());
                } else {
                    self.state.vc_changes = repo.changes().unwrap_or_default();
                }
            }
            if ui.button("Unstage selected").clicked()
                && let Some(path) = &selected
                && let Ok(repo) = StudioApplication::open_git_repository(&root)
            {
                if let Err(error) = repo.unstage(&[PathBuf::from(path)]) {
                    self.state.vc_error = Some(error.to_string());
                } else {
                    self.state.vc_changes = repo.changes().unwrap_or_default();
                }
            }
        });
        ui.text_edit_singleline(&mut self.state.vc_commit_message);
        if ui.button("Commit staged changes").clicked()
            && let Ok(repo) = StudioApplication::open_git_repository(&root)
        {
            match repo.commit(&self.state.vc_commit_message) {
                Ok(result) => {
                    self.state.vc_message = Some(result);
                    self.state.vc_changes = repo.changes().unwrap_or_default();
                    self.state.inspect_workspace();
                }
                Err(error) => self.state.vc_error = Some(error.to_string()),
            }
        }
        egui::ScrollArea::vertical()
            .max_height(240.0)
            .show(ui, |ui| {
                ui.code(&self.state.vc_diff);
            });
        if let Ok(repo) = StudioApplication::open_git_repository(&root)
            && let Ok(history) = repo.history(20)
        {
            ui.separator();
            ui.label("Recent commits");
            for commit in history {
                ui.monospace(format!(
                    "{}  {}  {}",
                    &commit.sha[..commit.sha.len().min(10)],
                    commit.authored_at,
                    commit.subject
                ));
            }
        }
    }

    fn start_git_remote_task(&mut self, root: &Path, action: GitRemoteAction) {
        let Ok(repo) = StudioApplication::open_git_repository(root) else {
            self.state.vc_error = Some("The selected folder is not a Git repository.".into());
            return;
        };
        match GitRemoteTask::start(
            repo.root().to_path_buf(),
            action,
            std::time::Duration::from_secs(600),
        ) {
            Ok(task) => {
                self.state.vc_remote_task = Some(task);
                self.state.vc_error = None;
                self.state.vc_message = Some("Remote operation queued…".into());
            }
            Err(error) => self.state.vc_error = Some(error.to_string()),
        }
    }

    fn editor(&mut self, ui: &mut egui::Ui) {
        let find_focus_requested = self.state.editor_focus == Some(EditorCommand::Find);
        if find_focus_requested {
            self.state.editor_focus = None;
        }
        self.state.editor_text_has_focus = false;
        ui.heading(if self.state.english {
            "Code editor"
        } else {
            "Editor di codice"
        });
        if let Some(error) = &self.state.editor_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if let Some(view) = self.state.large_log_view.clone() {
            ui.label(format!(
                "{} · {} bytes{}",
                view.path.display(),
                view.size_bytes,
                if view.truncated { " · tail view" } else { "" }
            ));
            if ui
                .button(if self.state.english {
                    "Close log view"
                } else {
                    "Chiudi log"
                })
                .clicked()
            {
                self.state.large_log_view = None;
            }
            egui::ScrollArea::both().show(ui, |ui| {
                ui.label(
                    egui::RichText::new(&view.text)
                        .monospace()
                        .size(f32::from(self.state.settings.editor_font_size)),
                );
            });
            return;
        }
        if self.state.editor_documents.is_empty() {
            ui.label(if self.state.english {
                "Open a file from the workspace explorer."
            } else {
                "Apri un file dall'esploratore del workspace."
            });
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for index in 0..self.state.editor_documents.len() {
                let document = &self.state.editor_documents[index];
                let mut title = document
                    .relative_path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                if document.is_dirty() {
                    title.push('●');
                }
                if ui
                    .selectable_label(self.state.active_editor == Some(index), title)
                    .clicked()
                {
                    self.state.active_editor = Some(index);
                }
                if ui.small_button("×").on_hover_text("Close tab").clicked() {
                    if document.is_dirty() {
                        self.state.pending_close_editor = Some(index);
                    } else {
                        self.close_editor_tab(index);
                    }
                }
            }
        });
        let Some(index) = self
            .state
            .active_editor
            .filter(|index| *index < self.state.editor_documents.len())
        else {
            return;
        };
        let mut save_requested =
            ui.input(|input| input.modifiers.command && input.key_pressed(egui::Key::S));
        let document = &mut self.state.editor_documents[index];
        if document.has_external_change() {
            ui.colored_label(egui::Color32::YELLOW, if self.state.english { "File changed outside the editor. Saving is disabled until you reopen it." } else { "File modificato esternamente. Salvataggio rifiutato; riapri il file per acquisire le modifiche." });
        }
        if document.is_read_only() {
            ui.colored_label(egui::Color32::YELLOW, if self.state.english { "Mixed line endings: viewing is safe. Choose a conversion before editing or saving." } else { "Terminatori misti: la consultazione è sicura. Scegli una conversione prima di modificare o salvare." });
            ui.horizontal(|ui| {
                if ui.button("Convert to LF…").clicked() {
                    document.convert_mixed_line_endings(LineEnding::Lf);
                }
                if ui.button("Convert to CRLF…").clicked() {
                    document.convert_mixed_line_endings(LineEnding::CrLf);
                }
            });
        }
        ui.horizontal(|ui| {
            if ui
                .button(if self.state.english {
                    "Save (Ctrl+S)"
                } else {
                    "Salva (Ctrl+S)"
                })
                .clicked()
            {
                save_requested = true;
            }
            ui.label(format!(
                "{} · {} lines",
                document.language,
                document.line_count()
            ));
        });
        ui.horizontal(|ui| {
            ui.label("Find");
            let find = ui.add_sized(
                [150.0, 24.0],
                egui::TextEdit::singleline(&mut self.state.editor_find).id_salt("editor-find"),
            );
            if find_focus_requested {
                find.request_focus();
            }
            if ui.button("Next").clicked() {
                self.state.editor_selection_query = self.state.editor_find.clone();
                let from = self.state.goto_offset.unwrap_or(0);
                self.state.goto_offset = document
                    .find(&self.state.editor_find, from.saturating_add(1))
                    .or_else(|| document.find(&self.state.editor_find, 0));
            }
            ui.label("Replace");
            ui.add_sized(
                [150.0, 24.0],
                egui::TextEdit::singleline(&mut self.state.editor_replace),
            );
            if ui
                .add_enabled(!document.is_read_only(), egui::Button::new("Replace all"))
                .clicked()
            {
                document.replace_all(&self.state.editor_find, &self.state.editor_replace);
            }
            ui.label("Go to line");
            ui.add_sized(
                [60.0, 24.0],
                egui::TextEdit::singleline(&mut self.state.editor_goto_line),
            );
            if ui.button("Go").clicked()
                && let Ok(line) = self.state.editor_goto_line.parse::<usize>()
            {
                match document.offset_of_line(line) {
                    Ok(offset) => self.state.goto_offset = Some(offset),
                    Err(error) => self.state.editor_error = Some(error.to_string()),
                }
            }
        });
        let line_count = document.line_count();
        let editor_read_only = document.is_read_only();
        let editor_font_size = f32::from(self.state.settings.editor_font_size.clamp(10, 32));
        egui::ScrollArea::vertical()
            .id_salt("editor-lines")
            .show(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        for line in 1..=line_count {
                            let mut label = egui::RichText::new(line.to_string())
                                .size(editor_font_size)
                                .monospace()
                                .color(egui::Color32::GRAY);
                            if self
                                .state
                                .editor_position
                                .is_some_and(|(current, _)| current == line)
                            {
                                label = label.background_color(if ui.visuals().dark_mode {
                                    egui::Color32::from_gray(52)
                                } else {
                                    egui::Color32::from_gray(225)
                                });
                            }
                            ui.label(label);
                        }
                    });
                    let mut layouter = syntax_layouter(
                        document.language.clone(),
                        editor_font_size,
                        self.state.editor_position.map(|(line, _)| line),
                    );
                    let editor_id =
                        ui.make_persistent_id(("source-editor", &document.relative_path));
                    let mut output = egui::TextEdit::multiline(&mut document.text)
                        .id(editor_id)
                        .font(egui::FontId::monospace(editor_font_size))
                        .code_editor()
                        .desired_width(f32::INFINITY)
                        .desired_rows(32)
                        .interactive(!editor_read_only)
                        .layouter(&mut layouter)
                        .show(ui);
                    self.state.editor_text_has_focus = output.response.has_focus();
                    if let Some(byte_offset) = self.state.goto_offset.take() {
                        let char_offset = document
                            .text
                            .get(..byte_offset)
                            .unwrap_or("")
                            .chars()
                            .count();
                        let cursor = egui::text::CCursor::new(char_offset);
                        output
                            .state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::one(cursor)));
                        output.state.store(ui.ctx(), editor_id);
                        output.response.request_focus();
                    }
                    if let Some(range) = output.cursor_range {
                        let cursor: usize = range.primary.index.into();
                        let before: String = document.text.chars().take(cursor).collect();
                        self.state.editor_position = Some((
                            before.matches('\n').count() + 1,
                            before
                                .rsplit('\n')
                                .next()
                                .unwrap_or_default()
                                .chars()
                                .count()
                                + 1,
                        ));
                        let range = range.as_sorted_char_range();
                        let start: usize = range.start.into();
                        let end: usize = range.end.into();
                        let selected: String = document
                            .text
                            .chars()
                            .skip(start)
                            .take(end.saturating_sub(start))
                            .collect();
                        if !selected.trim().is_empty() {
                            self.state.editor_selection_query = selected;
                        }
                    }
                });
            });
        if save_requested {
            match document.save() {
                Ok(()) => self.state.editor_error = None,
                Err(error) => self.state.editor_error = Some(error.to_string()),
            }
        }
        if !self.state.editor_selection_query.is_empty() {
            ui.label(format!(
                "Selected-text documentation query: {}",
                self.state.editor_selection_query
            ));
            if ui
                .button(if self.state.english {
                    "Search technical references"
                } else {
                    "Cerca riferimenti tecnici"
                })
                .clicked()
            {
                self.state.query = self.state.editor_selection_query.clone();
                self.state.run_search();
                self.state.requested_pane = Some(Pane::Search);
            }
        }
        if let Some(close_index) = self.state.pending_close_editor {
            let mut choice: Option<Option<bool>> = None;
            egui::Window::new(if self.state.english {
                "Unsaved changes"
            } else {
                "Modifiche non salvate"
            })
            .collapsible(false)
            .resizable(false)
            .show(ui.ctx(), |ui| {
                ui.label(if self.state.english {
                    "Save changes before closing this tab?"
                } else {
                    "Salvare le modifiche prima di chiudere la scheda?"
                });
                ui.horizontal(|ui| {
                    if ui.button("Save").clicked() {
                        choice = Some(Some(true));
                    }
                    if ui.button("Discard").clicked() {
                        choice = Some(Some(false));
                    }
                    if ui.button("Cancel").clicked() {
                        choice = Some(None);
                    }
                });
            });
            if let Some(choice) = choice {
                self.state.pending_close_editor = None;
                if choice == Some(true) {
                    if let Some(document) = self.state.editor_documents.get_mut(close_index) {
                        match document.save() {
                            Ok(()) => self.close_editor_tab(close_index),
                            Err(error) => self.state.editor_error = Some(error.to_string()),
                        }
                    }
                } else if choice == Some(false) {
                    self.close_editor_tab(close_index);
                }
            }
        }
    }

    fn close_editor_tab(&mut self, index: usize) {
        if index < self.state.editor_documents.len() {
            self.state.editor_documents.remove(index);
            self.state.active_editor = if self.state.editor_documents.is_empty() {
                None
            } else {
                Some(index.min(self.state.editor_documents.len() - 1))
            };
        }
    }

    fn tasks(&mut self, ui: &mut egui::Ui) {
        ui.heading(if self.state.english {
            "Background operations"
        } else {
            "Operazioni in background"
        });
        ui.label(format!(
            "Library root: {}",
            self.state.settings.library_root
        ));
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    self.state.scan_receiver.is_none(),
                    egui::Button::new(if self.state.english {
                        "Index library"
                    } else {
                        "Indicizza biblioteca"
                    }),
                )
                .clicked()
            {
                self.state.start_scan();
            }
            if ui
                .add_enabled(
                    self.state.scan_receiver.is_some(),
                    egui::Button::new(if self.state.english {
                        "Cancel"
                    } else {
                        "Annulla"
                    }),
                )
                .clicked()
                && let Some(token) = &self.state.scan_cancel
            {
                token.cancel();
            }
        });
        if let Some(progress) = &self.state.scan_progress {
            ui.label(format!("{:?}", progress.phase));
            ui.add(
                egui::ProgressBar::new(progress.completed as f32 / progress.total.max(1) as f32)
                    .show_percentage(),
            );
            ui.label(format!(
                "{} / {} - {}",
                progress.completed, progress.total, progress.relative_path
            ));
        }
        if let Some(report) = &self.state.scan_report {
            ui.label(format!("Scan: {} files, {} bytes hashed, {} unsupported; indexed {}, relocated {}, failures {}", report.scan.summary.total_files, report.scan.summary.bytes_hashed, report.scan.summary.unsupported, report.indexed, report.relocated, report.failures.len()));
            for failure in report.failures.iter().take(20) {
                ui.colored_label(
                    egui::Color32::LIGHT_RED,
                    format!("{}: {}", failure.relative_path, failure.error),
                );
            }
        }
        if let Some(error) = &self.state.scan_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
    }

    fn sources(&mut self, ui: &mut egui::Ui) {
        self.state.ensure_source_registry_view(false);
        ui.horizontal(|ui| {
            ui.heading(if self.state.english {
                "Sources"
            } else {
                "Fonti"
            });
            if ui
                .button(if self.state.english {
                    "Refresh registry"
                } else {
                    "Aggiorna registro"
                })
                .clicked()
            {
                self.state.ensure_source_registry_view(true);
            }
        });
        ui.collapsing("Advanced source configuration and discovery", |ui| {
        ui.heading(if self.state.english {
            "Official sources and updates"
        } else {
            "Fonti ufficiali e aggiornamenti"
        });
        ui.label(if self.state.english { "Manual HTTPS verification and acquisition are available. Transport and file integrity do not prove publisher authenticity or technical currency." } else { "Verifica HTTPS e acquisizione manuale sono disponibili. Trasporto e integrità del file non dimostrano autenticità del produttore o validità tecnica corrente." });
        path_setting(
            ui,
            if self.state.english {
                "Registry"
            } else {
                "Registro"
            },
            &mut self.state.settings.source_registry_path,
        );
        path_setting(
            ui,
            if self.state.english {
                "Catalog registry"
            } else {
                "Registro cataloghi"
            },
            &mut self.state.settings.catalog_registry_path,
        );
        ui.separator();
        ui.collapsing(
            if self.state.english { "Catalog discovery and coverage" } else { "Discovery cataloghi e copertura" },
            |ui| {
                match StudioApplication::official_catalogs(&self.state.settings.catalog_registry_path) {
                    Ok(catalogs) => {
                        if self.state.source_catalog_id != "__all__" && !catalogs.iter().any(|catalog| catalog.id == self.state.source_catalog_id) {
                            self.state.source_catalog_id = catalogs.first().map_or_else(String::new, |catalog| catalog.id.clone());
                        }
                        egui::ComboBox::from_id_salt("official-catalog-select")
                            .selected_text(if self.state.source_catalog_id == "__all__" { "All catalogs" } else { catalogs.iter().find(|catalog| catalog.id == self.state.source_catalog_id).map_or("Select catalog", |catalog| catalog.producer.as_str()) })
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut self.state.source_catalog_id, "__all__".into(), "All catalogs");
                                for catalog in &catalogs {
                                    ui.selectable_value(&mut self.state.source_catalog_id, catalog.id.clone(), format!("{} · {}", catalog.producer, catalog.category));
                                }
                            });
                        if let Some(selected) = catalogs.iter().find(|catalog| catalog.id == self.state.source_catalog_id) {
                            ui.hyperlink_to(&selected.catalog_url, &selected.catalog_url);
                            if let Some(note) = &selected.access_note { ui.weak(note); }
                        }
                        if ui.add_enabled(self.state.catalog_discovery_task.is_none(), egui::Button::new(if self.state.english { "Discover this catalog" } else { "Esplora questo catalogo" })).clicked() {
                            let database_path = self.state.application.as_ref().and_then(|app| app.database_path().ok().map(Path::to_path_buf));
                            if let Some(database_path) = database_path {
                                let registry_path = PathBuf::from(&self.state.settings.catalog_registry_path);
                                let catalog_id = self.state.source_catalog_id.clone();
                                self.state.catalog_discovery_task = Some(StudioApplication::start_official_catalog_discovery(
                                    registry_path,
                                    catalog_id,
                                    database_path,
                                    AcquisitionPolicy::default(),
                                ));
                                self.state.catalog_discovery_message = Some("Discovery in corso…".into());
                            } else {
                                self.state.catalog_discovery_message = Some("Collega un database Studio prima di confrontare la copertura locale.".into());
                            }
                        }
                        if let Some(message) = &self.state.catalog_discovery_message { ui.label(message); }
                        if let Some(task) = &self.state.catalog_discovery_task
                            && ui.small_button(if self.state.english {
                                "Cancel discovery"
                            } else {
                                "Annulla discovery"
                            }).clicked()
                        {
                            task.cancel();
                            self.state.catalog_discovery_message =
                                Some("Annullamento della discovery in corso…".into());
                        }
                        if let Ok(reports) = StudioApplication::official_catalog_reports(&self.state.settings.catalog_registry_path) {
                            for report in reports.iter().rev().take(6) {
                                ui.weak(format!(
                                    "{} · {} · {} candidate(s) · {}",
                                    report.catalog_id,
                                    catalog_status_label(report.status, self.state.english),
                                    report.candidates,
                                    report.detail
                                ));
                            }
                        }
                    }
                    Err(error) => { ui.colored_label(egui::Color32::LIGHT_RED, error.to_string()); }
                }
                if self.state.catalog_candidates.is_empty()
                    && let Ok(candidates) = StudioApplication::discovered_catalog_candidates(&self.state.settings.catalog_registry_path)
                {
                    self.state.catalog_candidates = candidates;
                }
                ui.label(if self.state.english { "Discovered links are candidates. Revisions, license, currency, and authenticity remain unverified unless explicit source evidence is available." } else { "I collegamenti trovati sono candidati. Revisione, licenza, aggiornamento e autenticità restano non verificati senza prove esplicite della fonte." });
                let mut register_ids = Vec::new();
                let visible_candidates = visible_catalog_candidates(
                    &self.state.catalog_candidates,
                    &self.state.source_catalog_id,
                ).into_iter().cloned().collect::<Vec<_>>();
                let grouped_candidates = studio_app::group_logical_documents(&visible_candidates, None);
                egui::ScrollArea::vertical().max_height(240.0).show(ui, |ui| {
                    for group in grouped_candidates {
                        let revision_label = group.current_revision.as_deref().map_or_else(|| "REVISION UNKNOWN".to_owned(), |revision| format!("ordered catalog candidate {revision} (unverified)"));
                        ui.collapsing(format!("{} · {} · {} · {} revisioni", group.producer, group.title, revision_label, group.revisions.len()), |ui| {
                            for candidate in &group.revisions {
                                let selected = self.state.catalog_selected.entry(candidate.id.clone()).or_default();
                                ui.horizontal(|ui| {
                                    ui.checkbox(selected, "");
                                    ui.label(format!("{} · {} · {:?}", candidate.revision.as_deref().unwrap_or("UNKNOWN"), candidate.status.as_str(), candidate.classification));
                                    ui.hyperlink_to("publication", &candidate.publication_url);
                                    if candidate.download_url.is_none() { ui.weak("HTML / no direct download"); }
                                });
                                for alternate in &candidate.alternate_urls { ui.small(alternate); }
                                if *selected { register_ids.push(candidate.id.clone()); }
                            }
                        });
                    }
                });
                if ui.add_enabled(!register_ids.is_empty(), egui::Button::new(if self.state.english { "Register selected for manual review/download" } else { "Registra selezionati per revisione e download manuale" })).clicked() {
                    for id in register_ids.clone() {
                        if let Some(candidate) = self.state.catalog_candidates.iter().find(|candidate| candidate.id == id) {
                            match StudioApplication::register_discovered_candidate(&self.state.settings.source_registry_path, candidate, self.state.source_scope) {
                                Ok(()) => { self.state.source_id = candidate.id.clone(); self.state.source_message = Some(format!("{} registrato come UNVERIFIED; download pianificati disabilitati.", candidate.title)); self.state.invalidate_source_registry_view(); }
                                Err(error) => self.state.source_message = Some(error.to_string()),
                            }
                        }
                        self.state.catalog_selected.insert(id, false);
                    }
                }
                if !register_ids.is_empty() {
                    ui.label(format!("{} candidate(s) selected; only candidates with a direct supported download URL can be acquired.", register_ids.len()));
                }
                if ui.add_enabled(!register_ids.is_empty() && register_ids.len() <= 32 && self.state.source_operation.is_none(), egui::Button::new(if self.state.english { "Download selected, validate and index" } else { "Scarica selezionati, valida e indicizza" })).clicked() {
                    let selected = register_ids.iter().filter_map(|id| self.state.catalog_candidates.iter().find(|candidate| &candidate.id == id)).cloned().collect::<Vec<_>>();
                    let source_path = PathBuf::from(&self.state.settings.source_registry_path);
                    let existing = StudioApplication::official_sources(&source_path).unwrap_or_default();
                    let mut eligible = Vec::new();
                    let mut rejected = Vec::new();
                    for candidate in selected {
                        if candidate.excluded || candidate.resource_kind != studio_app::CandidateResourceKind::DownloadableFile {
                            rejected.push(format!("{}: candidate is not an eligible downloadable technical artifact", candidate.title));
                            continue;
                        }
                        let Some(download_url) = candidate.download_url.as_deref() else {
                            rejected.push(format!("{}: no direct download URL", candidate.title));
                            continue;
                        };
                        if !existing.iter().any(|source| source.id == candidate.id)
                            && let Err(error) = StudioApplication::register_discovered_candidate(&source_path, &candidate, self.state.source_scope)
                        {
                            rejected.push(format!("{}: {error}", candidate.title));
                            continue;
                        }
                        if existing.iter().any(|source| source.id == candidate.id)
                            && let Err(error) = StudioApplication::select_official_source_artifact(&source_path, &candidate.id, download_url)
                        {
                            rejected.push(format!("{}: {error}", candidate.title));
                            continue;
                        }
                        eligible.push(candidate.id);
                    }
                    if eligible.is_empty() {
                        self.state.source_message = Some(format!("No selected document is ready for acquisition. {}", rejected.join("; ")));
                    } else {
                        let app_root = std::env::current_exe().ok().and_then(|path| path.parent().map(Path::to_path_buf)).unwrap_or_else(|| PathBuf::from("."));
                        self.state.stop_source_monitor();
                        self.state.source_operation = Some(StudioApplication::start_official_source_download_batch(
                            source_path,
                            eligible.clone(),
                            PathBuf::from(&self.state.settings.library_root),
                            app_root.join("data/downloads/staging"),
                            PathBuf::from(&self.state.settings.database_path),
                            self.state.source_acquisition_policy(),
                        ));
                        self.state.source_operation_error = None;
                        self.state.source_report = None;
                        self.state.source_message = Some(format!("Explicit batch started for {} source(s). {}", eligible.len(), rejected.join("; ")));
                    }
                    for id in register_ids { self.state.catalog_selected.insert(id, false); }
                }
            },
        );
        ui.separator();
        ui.horizontal(|ui| {
            ui.label("ID");
            ui.text_edit_singleline(&mut self.state.source_id);
            ui.label(if self.state.english {
                "Producer"
            } else {
                "Ente"
            });
            ui.text_edit_singleline(&mut self.state.source_producer);
        });
        ui.horizontal(|ui| {
            ui.label(if self.state.english {
                "Category"
            } else {
                "Categoria"
            });
            ui.text_edit_singleline(&mut self.state.source_category);
            ui.label("Architecture");
            ui.text_edit_singleline(&mut self.state.source_architecture);
        });
        ui.horizontal(|ui| {
            ui.label(if self.state.english {
                "Device family"
            } else {
                "Famiglia"
            });
            ui.text_edit_singleline(&mut self.state.source_family);
            ui.label("Version");
            ui.text_edit_singleline(&mut self.state.source_version);
            ui.label(if self.state.english {
                "Format"
            } else {
                "Formato"
            });
            ui.text_edit_singleline(&mut self.state.source_expected_format);
        });
        ui.horizontal(|ui| {
            ui.label("Official publication URL");
            ui.text_edit_singleline(&mut self.state.source_publication_url);
        });
        ui.horizontal(|ui| {
            ui.label("Download URL");
            ui.text_edit_singleline(&mut self.state.source_download_url);
        });
        ui.horizontal(|ui| {
            ui.label("Document ID");
            ui.text_edit_singleline(&mut self.state.source_document_id);
            ui.label("Revision");
            ui.text_edit_singleline(&mut self.state.source_revision);
            ui.label("Publication date");
            ui.text_edit_singleline(&mut self.state.source_publication_date);
        });
        ui.horizontal(|ui| {
            ui.label("Expected SHA256 (optional)");
            ui.text_edit_singleline(&mut self.state.source_expected_sha256);
            let has_download = !self.state.source_download_url.trim().is_empty();
            ui.add_enabled_ui(has_download, |ui| {
                ui.checkbox(
                    &mut self.state.source_auto_update_authorized,
                    if self.state.english {
                        "Allow scheduled downloads"
                    } else {
                        "Autorizza download pianificati"
                    },
                )
            });
        });
        ui.horizontal(|ui| {
            ui.label("License");
            ui.text_edit_singleline(&mut self.state.source_license);
            ui.label("Restrictions");
            ui.text_edit_singleline(&mut self.state.source_restrictions);
        });
        ui.horizontal(|ui| {
            ui.selectable_value(
                &mut self.state.source_scope,
                SourceScope::Library,
                if self.state.english {
                    "Library"
                } else {
                    "Biblioteca"
                },
            );
            ui.selectable_value(
                &mut self.state.source_scope,
                SourceScope::Workspace,
                "Workspace",
            );
        });
        if ui
            .button(if self.state.english {
                "Register source"
            } else {
                "Registra fonte"
            })
            .clicked()
        {
            let source = OfficialSource {
                id: self.state.source_id.trim().to_owned(),
                producer: self.state.source_producer.trim().to_owned(),
                document_title: None,
                resource_kind: if self.state.source_download_url.trim().is_empty() {
                    SourceResourceKind::HtmlDocumentation
                } else {
                    SourceResourceKind::DownloadableDocument
                },
                quarantined: false,
                category: self.state.source_category.trim().to_owned(),
                architecture: self.state.source_architecture.trim().to_owned(),
                device_family: nonempty_option(&self.state.source_family),
                version: nonempty_option(&self.state.source_version),
                expected_format: nonempty_option(&self.state.source_expected_format),
                expected_sha256: nonempty_option(&self.state.source_expected_sha256),
                metadata_provenance: [
                    ("producer".into(), MetadataProvenance::MaintainerEntered),
                    ("category".into(), MetadataProvenance::MaintainerEntered),
                    ("architecture".into(), MetadataProvenance::MaintainerEntered),
                    (
                        "publication_url".into(),
                        MetadataProvenance::MaintainerEntered,
                    ),
                ]
                .into_iter()
                .collect(),
                evidence: vec![SourceEvidence {
                    field: "registration".into(),
                    value: "Entered by maintainer; not independently verified".into(),
                    provenance: MetadataProvenance::MaintainerEntered,
                    evidence_url: None,
                    verified_at_unix: None,
                }],
                publication_url: self.state.source_publication_url.trim().to_owned(),
                download_url: if self.state.source_download_url.trim().is_empty() {
                    None
                } else {
                    Some(self.state.source_download_url.trim().to_owned())
                },
                document_id: nonempty_option(&self.state.source_document_id),
                revision: nonempty_option(&self.state.source_revision),
                publication_date: nonempty_option(&self.state.source_publication_date),
                sha256: None,
                etag: None,
                last_modified: None,
                last_checked_unix: None,
                license: nonempty_option(&self.state.source_license),
                restrictions: nonempty_option(&self.state.source_restrictions),
                auto_update_authorized: self.state.source_auto_update_authorized,
                authenticity_status: SourceStatus::Unverified,
                update_status: SourceStatus::Unverified,
                scope: self.state.source_scope,
                last_error: None,
            };
            match StudioApplication::register_official_source(
                &self.state.settings.source_registry_path,
                source,
            ) {
                Ok(()) => {
                    self.state.source_message = Some(
                        if self.state.english {
                            "Source registered as UNVERIFIED."
                        } else {
                            "Fonte registrata come UNVERIFIED."
                        }
                        .into(),
                    );
                    self.state.invalidate_source_registry_view();
                    self.state.save_settings();
                }
                Err(error) => self.state.source_message = Some(error.to_string()),
            }
        }
        ui.horizontal(|ui| {
            ui.label(if self.state.english {
                "Local candidate path"
            } else {
                "Percorso candidato locale"
            });
            ui.text_edit_singleline(&mut self.state.source_candidate_path);
        });
        if ui
            .add_enabled(
                self.state
                    .selected_source_can_download(self.state.source_id.trim()),
                egui::Button::new(if self.state.english {
                    "Stage candidate for selected source"
                } else {
                    "Prepara candidato per la fonte"
                }),
            )
            .clicked()
        {
            let root = std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| PathBuf::from("."));
            match StudioApplication::stage_official_candidate(
                &self.state.settings.source_registry_path,
                self.state.source_id.trim(),
                Path::new(&self.state.source_candidate_path),
                &root.join("data/downloads/staging"),
                512 * 1024 * 1024,
            ) {
                Ok(candidate) => {
                    self.state.source_message = Some(format!(
                        "Staged {} bytes, SHA256 {}. Integrity VERIFIED; authenticity UNVERIFIED. Not activated or indexed.",
                        candidate.size_bytes, candidate.sha256
                    ))
                }
                Err(error) => self.state.source_message = Some(error.to_string()),
            }
        }
        if ui
            .button(if self.state.english {
                "Check selected source"
            } else {
                "Verifica fonte selezionata"
            })
            .clicked()
        {
            self.state.stop_source_monitor();
            if self.state.source_operation.is_some() {
                self.state.source_operation_error =
                    Some("A source operation is already running.".into());
            } else {
                self.state.source_operation =
                    Some(StudioApplication::start_official_source_verification(
                        PathBuf::from(&self.state.settings.source_registry_path),
                        self.state.source_id.trim().to_owned(),
                        AcquisitionPolicy::default(),
                    ));
                self.state.source_operation_error = None;
                self.state.source_report = None;
            }
        }
        if ui
            .add_enabled(
                self.state.source_operation.is_none()
                    && self
                        .state
                        .selected_source_can_download(self.state.source_id.trim()),
                egui::Button::new(if self.state.english {
                    "Download, validate and index"
                } else {
                    "Scarica, valida e indicizza"
                }),
            )
            .clicked()
        {
            self.state.stop_source_monitor();
            let policy = self.state.source_acquisition_policy();
            let app_root = std::env::current_exe()
                .ok()
                .and_then(|path| path.parent().map(Path::to_path_buf))
                .unwrap_or_else(|| PathBuf::from("."));
            self.state.source_operation = Some(StudioApplication::start_official_source_download(
                PathBuf::from(&self.state.settings.source_registry_path),
                self.state.source_id.trim().to_owned(),
                PathBuf::from(&self.state.settings.library_root),
                app_root.join("data/downloads/staging"),
                PathBuf::from(&self.state.settings.database_path),
                policy,
            ));
            self.state.source_operation_error = None;
            self.state.source_report = None;
        }
        if let Some(operation) = &self.state.source_operation {
            ui.horizontal(|ui| {
                if ui
                    .button(if self.state.english {
                        "Cancel"
                    } else {
                        "Annulla"
                    })
                    .clicked()
                {
                    operation.cancel();
                    self.state.source_message =
                        Some("Annullamento dell’operazione in corso…".into());
                }
                if let Some(progress) = &self.state.source_progress {
                    let fraction = progress
                        .total_bytes
                        .map(|total| progress.downloaded_bytes as f32 / total.max(1) as f32)
                        .unwrap_or(0.0)
                        .clamp(0.0, 1.0);
                    ui.add(egui::ProgressBar::new(fraction).show_percentage());
                    ui.label(format!(
                        "{:?}: {} / {:?} progress units; current source {}",
                        progress.phase,
                        progress.downloaded_bytes,
                        progress.total_bytes,
                        progress.source_id
                    ));
                } else {
                    ui.label("Checking source…");
                }
            });
        }
        if let Some(error) = &self.state.source_operation_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
        }
        if let Some(report) = &self.state.source_report {
            ui.label(format!(
                "{:?} · {} bytes · {} · SHA256 {}",
                report.status,
                report.bytes,
                report.relative_path.as_deref().unwrap_or("unchanged"),
                report.sha256.as_deref().unwrap_or("UNKNOWN")
            ));
        }
        if let Some(message) = &self.state.source_message {
            ui.label(message);
        }
        ui.separator();
        });
        render_registered_source_groups(ui, self.state);
        match self.state.source_registry_view.as_ref() {
            Some(SourceRegistryViewCache {
                result: Ok(view), ..
            }) if !view.snapshot.activities.is_empty() => {
                ui.separator();
                ui.strong(if self.state.english {
                    "Recent source activity"
                } else {
                    "Attività recenti"
                });
                for activity in view.snapshot.activities.iter().rev().take(10) {
                    ui.small(format!(
                        "{} · {:?} · {} · {}",
                        activity.source_id, activity.status, activity.event, activity.detail
                    ));
                }
            }
            Some(SourceRegistryViewCache { result: Ok(_), .. }) => {}
            Some(SourceRegistryViewCache {
                result: Err(error), ..
            }) => {
                ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
            }
            None => {}
        }
        ui.weak("Automatic discovery, scheduled checks/downloads, missing-reference catalog, notifications, and retrying an indexing failure from quarantine remain incomplete. HTTPS transport and file integrity do not authenticate the publisher.");
    }
}

fn metric(ui: &mut egui::Ui, label: &str, value: String) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.label(egui::RichText::new(value).size(24.0).strong());
        ui.label(label);
    });
}

fn source_document_summary(
    group: &studio_app::RegisteredDocumentGroup,
    matches: &[&studio_app::DocumentMetadata],
    library_root: &Path,
    local_lookup_available: bool,
) -> SourceDocumentSummary {
    let indexed = !matches.is_empty();
    let identity_match_available = group.sources.iter().any(|source| {
        source
            .document_id
            .as_deref()
            .is_some_and(|id| !id.trim().is_empty())
            || source.sha256.as_deref().is_some_and(is_sha256)
    }) || group
        .revisions
        .iter()
        .any(|revision| is_sha256(&revision.sha256));
    let local_present = local_lookup_available
        && (matches
            .iter()
            .any(|document| safe_local_file_exists(library_root, &document.path))
            || group
                .revisions
                .iter()
                .filter(|revision| revision.active)
                .any(|revision| safe_local_file_exists(library_root, &revision.relative_path)));
    let indexing_label = if !local_lookup_available {
        "Stato indice non verificato"
    } else if indexed {
        if group
            .revisions
            .iter()
            .any(|revision| revision.indexing_status == SourceStatus::Partial)
        {
            "Indicizzato parzialmente"
        } else {
            "Indicizzato"
        }
    } else if local_present {
        "Presente, da indicizzare"
    } else if identity_match_available {
        "Non indicizzato"
    } else {
        "Stato indice non determinabile"
    };
    let local_presence_label = if !local_lookup_available {
        "Presenza locale non verificata"
    } else if local_present {
        "Presente localmente"
    } else if indexed {
        "Record indice presente, file mancante"
    } else if identity_match_available {
        "Documento locale mancante"
    } else {
        "Presenza locale non determinabile"
    };
    let local_hashes = matches
        .iter()
        .filter_map(|document| document.sha256.as_deref())
        .collect::<Vec<_>>();
    let active_revisions = group
        .revisions
        .iter()
        .filter(|revision| revision.active)
        .collect::<Vec<_>>();
    let local_revision_label = match active_revisions.as_slice() {
        [revision] => revision
            .revision
            .as_deref()
            .or(revision.version.as_deref())
            .map(|value| format!("Revisione locale {value}"))
            .unwrap_or_else(|| "Revisione locale ignota".into()),
        [] => "Revisione locale ignota".into(),
        _ => "Revisioni locali attive ambigue".into(),
    };
    let integrity_label = local_integrity_summary(group, &local_hashes);
    let has_update = group
        .sources
        .iter()
        .any(|source| source.update_status == SourceStatus::Outdated)
        || (group.remote_revision_verified
            && local_present
            && active_revisions.len() == 1
            && active_revisions[0]
                .revision
                .as_deref()
                .or(active_revisions[0].version.as_deref())
                != group.remote_revision.as_deref());
    let has_problem = group.sources.iter().any(|source| {
        source.last_error.is_some()
            || matches!(
                source.update_status,
                SourceStatus::Unreachable
                    | SourceStatus::RestrictedAccess
                    | SourceStatus::Invalid
                    | SourceStatus::Missing
                    | SourceStatus::Partial
            )
    }) || group.revisions.iter().any(|revision| {
        matches!(
            revision.indexing_status,
            SourceStatus::Partial | SourceStatus::Invalid | SourceStatus::Missing
        )
    });
    let unverified = !group.remote_revision_verified
        || group
            .sources
            .iter()
            .any(|source| source.authenticity_status != SourceStatus::Verified)
        || group
            .revisions
            .iter()
            .any(|revision| revision.authenticity_status != SourceStatus::Verified);
    let present_and_updated = local_present
        && group.remote_revision_verified
        && active_revisions.len() == 1
        && active_revisions[0]
            .revision
            .as_deref()
            .or(active_revisions[0].version.as_deref())
            == group.remote_revision.as_deref();
    let remote_revision_label = if group.remote_revision_verified {
        format!(
            "Remota verificata {}",
            group.remote_revision.as_deref().unwrap_or("ignota")
        )
    } else if let Some(revision) = &group.remote_revision {
        format!("Dichiarata {revision}, verifica insufficiente")
    } else if group.revision_ordering == studio_app::RevisionOrdering::Ambiguous {
        "Ordine remoto da verificare".into()
    } else {
        "Revisione remota ignota".into()
    };
    let update_label = if has_update {
        "Aggiornamento disponibile".into()
    } else if group
        .sources
        .iter()
        .any(|source| source.update_status == SourceStatus::RestrictedAccess)
    {
        "Accesso ristretto".into()
    } else if group
        .sources
        .iter()
        .any(|source| source.update_status == SourceStatus::Unreachable)
    {
        "Fonte irraggiungibile".into()
    } else if present_and_updated {
        "Presente e aggiornato secondo revisione verificata".into()
    } else if group.remote_revision_verified {
        "Revisione remota verificata; confronto locale non conclusivo".into()
    } else if group.revision_ordering == studio_app::RevisionOrdering::Ambiguous {
        "Ordine delle revisioni da verificare".into()
    } else {
        "Revisione remota ignota o da verificare".into()
    };
    SourceDocumentSummary {
        local_present,
        identity_match_available,
        has_update,
        has_problem,
        unverified,
        present_and_updated,
        local_presence_label,
        indexing_label,
        local_revision_label,
        integrity_label: integrity_label.to_owned(),
        remote_revision_label,
        update_label,
    }
}

fn is_sha256(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn source_status_filter_matches(
    filter: SourceDocumentFilter,
    summary: &SourceDocumentSummary,
) -> bool {
    match filter {
        SourceDocumentFilter::All => true,
        SourceDocumentFilter::Missing => summary.identity_match_available && !summary.local_present,
        SourceDocumentFilter::UpdatesAvailable => summary.has_update,
        SourceDocumentFilter::Problems => summary.has_problem,
        SourceDocumentFilter::Unverified => summary.unverified,
        SourceDocumentFilter::PresentAndUpdated => summary.present_and_updated,
    }
}

fn source_group_matches_search(group: &studio_app::RegisteredDocumentGroup, query: &str) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || [
            group.title.as_str(),
            group.producer.as_str(),
            group.category.as_str(),
            group.architecture.as_deref().unwrap_or_default(),
            group.device_family.as_deref().unwrap_or_default(),
        ]
        .into_iter()
        .any(|field| field.to_lowercase().contains(&query))
        || group.sources.iter().any(|source| {
            source.id.to_lowercase().contains(&query)
                || source.publication_url.to_lowercase().contains(&query)
        })
}

fn start_source_verification_batch(state: &mut StudioState, source_ids: Vec<String>, reason: &str) {
    if source_ids.is_empty() || source_ids.len() > 32 {
        state.source_message = Some(format!(
            "Controllo non avviato: selezionare da 1 a 32 fonti esplicite (selezionate: {}).",
            source_ids.len()
        ));
        return;
    }
    if state.source_operation.is_some() {
        state.source_message = Some("Un’operazione Fonti è già in corso.".into());
        return;
    }
    state.stop_source_monitor();
    state.source_operation = Some(StudioApplication::start_official_source_verification_batch(
        PathBuf::from(&state.settings.source_registry_path),
        source_ids.clone(),
        AcquisitionPolicy::default(),
    ));
    state.source_progress = None;
    state.source_report = None;
    state.source_operation_error = None;
    state.source_message = Some(format!(
        "Controllo esplicito avviato per {} fonte/i ({reason}); nessun download verrà eseguito.",
        source_ids.len()
    ));
}

fn render_registered_source_groups(ui: &mut egui::Ui, state: &mut StudioState) {
    state.ensure_source_registry_view(false);
    let Some(cache) = state.source_registry_view.as_ref() else {
        ui.weak("Source registry has not been loaded.");
        return;
    };
    let view = match &cache.result {
        Ok(view) => Arc::clone(view),
        Err(error) => {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
            return;
        }
    };
    let groups = &view.snapshot.groups;
    let producers = groups
        .iter()
        .map(|group| group.producer.clone())
        .collect::<BTreeSet<_>>();
    let categories = groups
        .iter()
        .map(|group| group.category.clone())
        .collect::<BTreeSet<_>>();
    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("registered-source-producer-filter")
            .selected_text(if state.source_filter_producer == "__all__" {
                "All producers"
            } else {
                &state.source_filter_producer
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut state.source_filter_producer,
                    "__all__".into(),
                    "All producers",
                );
                for producer in &producers {
                    ui.selectable_value(
                        &mut state.source_filter_producer,
                        producer.clone(),
                        producer,
                    );
                }
            });
        egui::ComboBox::from_id_salt("registered-source-category-filter")
            .selected_text(if state.source_filter_category == "__all__" {
                "All categories"
            } else {
                &state.source_filter_category
            })
            .show_ui(ui, |ui| {
                ui.selectable_value(
                    &mut state.source_filter_category,
                    "__all__".into(),
                    "All categories",
                );
                for category in &categories {
                    ui.selectable_value(
                        &mut state.source_filter_category,
                        category.clone(),
                        category,
                    );
                }
            });
    });
    let mut filters_changed = false;
    ui.horizontal(|ui| {
        ui.label("Search");
        filters_changed |= ui
            .add_sized(
                [220.0, 24.0],
                egui::TextEdit::singleline(&mut state.source_search),
            )
            .changed();
        let response = egui::ComboBox::from_id_salt("registered-source-status-filter")
            .selected_text(match state.source_filter_status {
                SourceDocumentFilter::All => "All states",
                SourceDocumentFilter::Missing => "Missing locally",
                SourceDocumentFilter::UpdatesAvailable => "Updates available",
                SourceDocumentFilter::Problems => "Problems / errors",
                SourceDocumentFilter::Unverified => "Unverified / unknown",
                SourceDocumentFilter::PresentAndUpdated => "Present and current",
            })
            .show_ui(ui, |ui| {
                for (value, label) in [
                    (SourceDocumentFilter::All, "All states"),
                    (SourceDocumentFilter::Missing, "Missing locally"),
                    (SourceDocumentFilter::UpdatesAvailable, "Updates available"),
                    (SourceDocumentFilter::Problems, "Problems / errors"),
                    (SourceDocumentFilter::Unverified, "Unverified / unknown"),
                    (
                        SourceDocumentFilter::PresentAndUpdated,
                        "Present and current",
                    ),
                ] {
                    ui.selectable_value(&mut state.source_filter_status, value, label);
                }
            });
        filters_changed |= response.response.changed();
        let response = egui::ComboBox::from_id_salt("registered-source-sort")
            .selected_text(match state.source_sort_order {
                SourceDocumentSort::CategoryProducerTitle => "Sort: category",
                SourceDocumentSort::ProducerTitle => "Sort: producer",
                SourceDocumentSort::UpdatesFirst => "Sort: updates first",
                SourceDocumentSort::RecentlyChecked => "Sort: recently checked",
            })
            .show_ui(ui, |ui| {
                for (value, label) in [
                    (SourceDocumentSort::CategoryProducerTitle, "Sort: category"),
                    (SourceDocumentSort::ProducerTitle, "Sort: producer"),
                    (SourceDocumentSort::UpdatesFirst, "Sort: updates first"),
                    (
                        SourceDocumentSort::RecentlyChecked,
                        "Sort: recently checked",
                    ),
                ] {
                    ui.selectable_value(&mut state.source_sort_order, value, label);
                }
            });
        filters_changed |= response.response.changed();
    });
    if filters_changed {
        state.source_page = 0;
    }
    if let Some(error) = &view.local_lookup_error {
        ui.weak(format!("Stato locale non verificato: {error}"));
    }
    let filter_key = SourceFilterKey {
        producer: state.source_filter_producer.clone(),
        category: state.source_filter_category.clone(),
        query: state.source_search.clone(),
        status: state.source_filter_status,
        sort: state.source_sort_order,
    };
    let filtered_rows_current = state
        .source_filtered_rows
        .as_ref()
        .is_some_and(|cached| cached.key == filter_key);
    if !filtered_rows_current {
        let group_indices = filtered_source_group_indices(groups, &view.summaries, &filter_key);
        let source_ids = group_indices
            .iter()
            .flat_map(|index| {
                groups[*index]
                    .sources
                    .iter()
                    .map(|source| source.id.clone())
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        let library_source_ids = group_indices
            .iter()
            .flat_map(|index| {
                groups[*index]
                    .sources
                    .iter()
                    .filter(|source| source.scope == SourceScope::Library)
                    .map(|source| source.id.clone())
            })
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect::<Vec<_>>();
        state.source_filtered_rows = Some(SourceFilteredRows {
            key: filter_key,
            group_indices: Arc::from(group_indices),
            source_ids: Arc::from(source_ids),
            library_source_ids: Arc::from(library_source_ids),
        });
    }
    let Some(cached_rows) = state.source_filtered_rows.as_ref() else {
        return;
    };
    let filtered_rows = Arc::clone(&cached_rows.group_indices);
    let filtered_source_ids = Arc::clone(&cached_rows.source_ids);
    let library_source_ids = Arc::clone(&cached_rows.library_source_ids);
    state.source_check_selected.retain(|id| {
        groups
            .iter()
            .any(|group| group.sources.iter().any(|source| &source.id == id))
    });
    let selected_check_ids = state
        .source_check_selected
        .iter()
        .cloned()
        .collect::<Vec<_>>();
    ui.horizontal(|ui| {
        let selected_valid = !selected_check_ids.is_empty() && selected_check_ids.len() <= 32;
        if ui
            .add_enabled(
                selected_valid && state.source_operation.is_none(),
                egui::Button::new(format!("Check selected ({})", selected_check_ids.len())),
            )
            .clicked()
        {
            start_source_verification_batch(
                state,
                selected_check_ids.clone(),
                "Selezione esplicita",
            );
        }
        let filtered_valid = !filtered_source_ids.is_empty() && filtered_source_ids.len() <= 32;
        if ui
            .add_enabled(
                filtered_valid && state.source_operation.is_none(),
                egui::Button::new(format!(
                    "Check filtered documents ({})",
                    filtered_source_ids.len()
                )),
            )
            .clicked()
        {
            start_source_verification_batch(state, filtered_source_ids.to_vec(), "Filtri correnti");
        }
        let library_valid = !library_source_ids.is_empty() && library_source_ids.len() <= 32;
        if ui
            .add_enabled(
                library_valid && state.source_operation.is_none(),
                egui::Button::new(format!(
                    "Check library sources ({})",
                    library_source_ids.len()
                )),
            )
            .clicked()
        {
            start_source_verification_batch(
                state,
                library_source_ids.to_vec(),
                "Fonti della biblioteca filtrate",
            );
        }
    });
    let page_size = 40usize;
    let (page, page_count, page_start, page_end) =
        source_page_window(filtered_rows.len(), state.source_page, page_size);
    state.source_page = page;
    ui.horizontal(|ui| {
        ui.label(format!(
            "{} logical document(s) · page {}/{} · max {} rows",
            filtered_rows.len(),
            state.source_page + 1,
            page_count,
            page_size
        ));
        if ui
            .add_enabled(state.source_page > 0, egui::Button::new("Previous"))
            .clicked()
        {
            state.source_page -= 1;
        }
        if ui
            .add_enabled(
                state.source_page + 1 < page_count,
                egui::Button::new("Next"),
            )
            .clicked()
        {
            state.source_page += 1;
        }
    });
    if filtered_rows.is_empty() {
        ui.weak("No registered source documents match these filters.");
    }
    for index in &filtered_rows[page_start..page_end] {
        let group = &groups[*index];
        let summary = &view.summaries[*index];
        let indexing = summary.indexing_label;
        let local_presence = summary.local_presence_label;
        let remote_revision = if group.remote_revision_verified {
            format!(
                "Revisione remota verificata: {} (metadati fonte e controllo remoto)",
                group.remote_revision.as_deref().unwrap_or("UNKNOWN")
            )
        } else if let Some(revision) = &group.remote_revision {
            format!("Revisione dichiarata: {revision}; verifica non sufficiente")
        } else if group.revision_ordering == studio_app::RevisionOrdering::Ambiguous {
            "Ordine delle revisioni da verificare".into()
        } else {
            "Revisione remota sconosciuta".into()
        };
        let update_state = if group
            .sources
            .iter()
            .any(|source| source.update_status == SourceStatus::Outdated)
        {
            "Aggiornamento disponibile"
        } else if group
            .sources
            .iter()
            .any(|source| source.update_status == SourceStatus::RestrictedAccess)
        {
            "Accesso ristretto"
        } else if group
            .sources
            .iter()
            .any(|source| source.update_status == SourceStatus::Unreachable)
        {
            "Fonte irraggiungibile"
        } else if group
            .sources
            .iter()
            .all(|source| source.update_status == SourceStatus::Verified)
        {
            "Controllo remoto completato; autenticità separata"
        } else {
            "Verifica richiesta o limitata"
        };
        ui.collapsing(format!(
            "{} · {} · {} · {} · {} · {} · {} · {}",
            group.producer,
            group.title,
            group.category,
            summary.local_presence_label,
            summary.indexing_label,
            summary.local_revision_label,
            summary.remote_revision_label,
            summary.update_label,
        ), |ui| {
            ui.label(format!(
                "{} · {} · {} · {}",
                group.category,
                group.architecture.as_deref().unwrap_or("architettura n.d."),
                local_presence,
                indexing
            ));
            ui.label(format!("{} · integrità locale: {}", summary.local_revision_label, summary.integrity_label));
            ui.label("Autenticità del produttore: consultare lo stato di ogni fonte e revisione nei dettagli.");
            ui.label(format!("Device family: {}", group.device_family.as_deref().unwrap_or("unknown")));
            ui.label(remote_revision);
            ui.label(update_state);
            if let Some(reason) = group
                .sources
                .iter()
                .find_map(|source| source.last_error.as_deref())
            {
                ui.weak(reason);
            }
            if group.revision_ordering == studio_app::RevisionOrdering::Ambiguous
                || group.revision_ordering == studio_app::RevisionOrdering::Unknown
            {
                ui.weak("La revisione corrente non viene scelta arbitrariamente.");
            }
            ui.weak("Disponibilità, indicizzazione, integrità, autenticità e aggiornamento restano stati distinti. HTTPS e SHA256 non dimostrano l'identità del produttore o la validità tecnica.");
            ui.collapsing("URL alternativi", |ui| {
                for url in &group.alternate_urls {
                    ui.hyperlink_to(url, url);
                }
            });
            for source in &group.sources {
                ui.collapsing(
                    format!(
                        "Fonte {} · {} · {:?}",
                        source.id,
                        source
                            .revision
                            .as_deref()
                            .or(source.version.as_deref())
                            .unwrap_or("UNKNOWN"),
                        source.update_status
                    ),
                    |ui| {
                        ui.hyperlink_to(&source.publication_url, &source.publication_url);
                        if let Some(download_url) = &source.download_url {
                            ui.hyperlink_to(download_url, download_url);
                        }
                        let mut checked = state.source_check_selected.contains(&source.id);
                        if ui.checkbox(&mut checked, "Include this exact source in next check").changed() {
                            if checked {
                                state.source_check_selected.insert(source.id.clone());
                            } else {
                                state.source_check_selected.remove(&source.id);
                            }
                        }
                        if ui
                            .add_enabled(
                                state.source_operation.is_none(),
                                egui::Button::new("Check this source"),
                            )
                            .clicked()
                        {
                            start_source_verification_batch(
                                state,
                                vec![source.id.clone()],
                                "Controllo fonte selezionata",
                            );
                        }
                        if let Some(last_error) = &source.last_error {
                            ui.weak(last_error);
                        }
                        if ui.small_button("Seleziona questa fonte").clicked() {
                            state.source_id = source.id.clone();
                        }
                        let mut authorized = source.auto_update_authorized;
                        ui.add_enabled_ui(source.can_download(), |ui| {
                            if ui
                                .checkbox(
                                    &mut authorized,
                                    "Autorizza aggiornamenti pianificati per questa fonte",
                                )
                                .changed()
                            {
                                match StudioApplication::authorize_official_source_updates(
                                    &state.settings.source_registry_path,
                                    &source.id,
                                    authorized,
                                ) {
                                    Ok(()) => {
                                        state.source_message =
                                            Some(format!("{}: autorizzazione aggiornata.", source.id));
                                        state.invalidate_source_registry_view();
                                    }
                                    Err(error) => state.source_message = Some(error.to_string()),
                                }
                            }
                        });
                        if !source.can_download() {
                            ui.weak(if source.quarantined {
                                "Fonte in quarantena: acquisizione disabilitata."
                            } else if source.resource_kind != SourceResourceKind::DownloadableDocument {
                                "Questa pagina non è un artefatto scaricabile."
                            } else {
                                "URL diretto di download non disponibile."
                            });
                        }
                        ui.label(format!(
                            "Autenticità {:?} · aggiornamento {:?} · ultimo controllo {}",
                            source.authenticity_status,
                            source.update_status,
                            source
                                .last_checked_unix
                                .map_or_else(|| "MAI".into(), format_unix_timestamp)
                        ));
                        for evidence in &source.evidence {
                            ui.weak(format!(
                                "{} · {:?} · {}",
                                evidence.field, evidence.provenance, evidence.value
                            ));
                        }
                    },
                );
            }
            ui.collapsing("Storico revisioni locali", |ui| {
                if group.revisions.is_empty() {
                    ui.weak("Nessuna revisione locale registrata.");
                }
                for revision in &group.revisions {
                    let source = group
                        .sources
                        .iter()
                        .find(|source| source.id == revision.source_id);
                    ui.group(|ui| {
                        ui.strong(format!(
                            "{} · {} · {}",
                            revision
                                .revision
                                .as_deref()
                                .or(revision.version.as_deref())
                                .unwrap_or("UNKNOWN"),
                            revision.publication_date.as_deref().unwrap_or("data n.d."),
                            if revision.active { "attiva" } else { "storica" }
                        ));
                        ui.label(format!(
                            "SHA256 {} · integrità registrata {:?} · autenticità {:?} · indicizzazione {:?}",
                            revision.sha256,
                            revision.integrity_status,
                            revision.authenticity_status,
                            revision.indexing_status
                        ));
                        ui.label(format!(
                            "Percorso locale {} · scaricata {} · source_id {}",
                            revision.relative_path,
                            format_unix_timestamp(revision.downloaded_at_unix),
                            revision.source_id
                        ));
                        if let Some(source) = source {
                            ui.hyperlink_to(&source.publication_url, &source.publication_url);
                            if let Some(download_url) = &source.download_url {
                                ui.hyperlink_to(download_url, download_url);
                            }
                        }
                        if matches!(
                            revision.indexing_status,
                            SourceStatus::Partial | SourceStatus::Invalid | SourceStatus::Missing
                        ) && source.is_some_and(|source| !source.quarantined)
                            && ui
                                .add_enabled(
                                    state.source_operation.is_none(),
                                    egui::Button::new("Retry indexing this exact local revision"),
                                )
                                .clicked()
                        {
                            state.stop_source_monitor();
                            state.source_operation = Some(
                                StudioApplication::start_official_source_revision_reindex(
                                    PathBuf::from(&state.settings.source_registry_path),
                                    revision.id.clone(),
                                    PathBuf::from(&state.settings.library_root),
                                    PathBuf::from(&state.settings.database_path),
                                    AcquisitionPolicy::default(),
                                ),
                            );
                            state.source_progress = None;
                            state.source_report = None;
                            state.source_operation_error = None;
                            state.source_message = Some(format!(
                                "Re-indexing revision {} after exact SHA256 verification; no download will run.",
                                revision.id
                            ));
                        }
                    });
                }
            });
        });
    }
}

fn filtered_source_group_indices(
    groups: &[studio_app::RegisteredDocumentGroup],
    summaries: &[SourceDocumentSummary],
    key: &SourceFilterKey,
) -> Vec<usize> {
    let mut indices = (0..groups.len())
        .filter(|index| {
            summaries.get(*index).is_some_and(|summary| {
                source_group_matches_filters(
                    &groups[*index],
                    &key.producer,
                    &key.category,
                    &key.query,
                ) && source_status_filter_matches(key.status, summary)
            })
        })
        .collect::<Vec<_>>();
    indices.sort_by(|left_index, right_index| {
        let left = &groups[*left_index];
        let right = &groups[*right_index];
        let left_state = &summaries[*left_index];
        let right_state = &summaries[*right_index];
        match key.sort {
            SourceDocumentSort::CategoryProducerTitle => left
                .category
                .cmp(&right.category)
                .then_with(|| left.producer.cmp(&right.producer))
                .then_with(|| left.title.cmp(&right.title)),
            SourceDocumentSort::ProducerTitle => left
                .producer
                .cmp(&right.producer)
                .then_with(|| left.title.cmp(&right.title)),
            SourceDocumentSort::UpdatesFirst => right_state
                .has_update
                .cmp(&left_state.has_update)
                .then_with(|| left.producer.cmp(&right.producer))
                .then_with(|| left.title.cmp(&right.title)),
            SourceDocumentSort::RecentlyChecked => right
                .sources
                .iter()
                .filter_map(|source| source.last_checked_unix)
                .max()
                .cmp(
                    &left
                        .sources
                        .iter()
                        .filter_map(|source| source.last_checked_unix)
                        .max(),
                )
                .then_with(|| left.producer.cmp(&right.producer))
                .then_with(|| left.title.cmp(&right.title)),
        }
    });
    indices
}

fn source_group_matches_filters(
    group: &studio_app::RegisteredDocumentGroup,
    producer: &str,
    category: &str,
    query: &str,
) -> bool {
    (producer == "__all__" || group.producer == producer)
        && (category == "__all__" || group.category == category)
        && source_group_matches_search(group, query)
}

fn source_page_window(
    item_count: usize,
    requested_page: usize,
    page_size: usize,
) -> (usize, usize, usize, usize) {
    let page_size = page_size.max(1);
    let page_count = item_count.div_ceil(page_size).max(1);
    let page = requested_page.min(page_count - 1);
    let start = page * page_size;
    let end = (start + page_size).min(item_count);
    (page, page_count, start, end)
}

fn local_integrity_summary(
    group: &studio_app::RegisteredDocumentGroup,
    local_hashes: &[&str],
) -> &'static str {
    let known_hashes = group
        .revisions
        .iter()
        .map(|revision| revision.sha256.as_str())
        .chain(
            group
                .sources
                .iter()
                .filter_map(|source| source.sha256.as_deref()),
        )
        .collect::<BTreeSet<_>>();
    if local_hashes.iter().any(|hash| known_hashes.contains(hash)) {
        "SHA256 dell'indice coincide con una revisione conservata"
    } else if !local_hashes.is_empty() {
        "ID documento corrisponde; SHA256 diverso dalle revisioni conservate"
    } else {
        "Sconosciuta: nessun hash confrontabile"
    }
}

fn safe_local_file_exists(root: &Path, path: &str) -> bool {
    let Ok(root) = root.canonicalize() else {
        return false;
    };
    let value = Path::new(path);
    let candidate = if value.is_absolute() {
        value.to_path_buf()
    } else {
        if value
            .components()
            .any(|component| !matches!(component, std::path::Component::Normal(_)))
        {
            return false;
        }
        root.join(value)
    };
    candidate
        .canonicalize()
        .is_ok_and(|candidate| candidate.starts_with(root) && candidate.is_file())
}

fn visible_catalog_candidates<'a>(
    candidates: &'a [CatalogCandidate],
    selected_catalog: &str,
) -> Vec<&'a CatalogCandidate> {
    candidates
        .iter()
        .filter(|candidate| {
            !candidate.excluded
                && (selected_catalog == "__all__" || candidate.catalog_id == selected_catalog)
        })
        .collect()
}

fn format_unix_timestamp(timestamp: u64) -> String {
    let days = (timestamp / 86_400) as i64;
    let seconds = timestamp % 86_400;
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    year += i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02} {:02}:{:02} UTC",
        seconds / 3600,
        (seconds % 3600) / 60
    )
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

#[cfg(test)]
mod docking_tests {
    use super::*;

    #[test]
    fn ctrl_f_uses_editor_find_only_when_editor_text_has_focus() {
        assert_eq!(
            find_shortcut_target(true),
            FindShortcutTarget::Editor,
            "Ctrl+F in the code editor must open its local find field"
        );
        assert_eq!(
            find_shortcut_target(false),
            FindShortcutTarget::Global,
            "Ctrl+F elsewhere must focus global search"
        );
    }

    #[test]
    fn restricted_catalog_status_is_named_as_access_denied_in_both_languages() {
        assert!(
            catalog_status_label(studio_app::CatalogMatchStatus::RestrictedAccess, true)
                .contains("Access denied")
        );
        assert!(
            catalog_status_label(studio_app::CatalogMatchStatus::RestrictedAccess, false)
                .contains("Accesso negato")
        );
    }

    #[test]
    fn project_explorer_file_reuses_existing_editor_tab_and_session_names_normalize() {
        let root = std::env::temp_dir().join(format!(
            "specweave-open-tab-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let file = root.join("lib.rs");
        std::fs::write(&file, "pub fn sample() {}\n").unwrap();
        let document =
            EditorDocument::open(file.clone(), PathBuf::from("src/lib.rs"), 4096).unwrap();
        assert_eq!(
            existing_editor_tab_index(&[document], Path::new("src/lib.rs")),
            Some(0)
        );
        assert_eq!(
            normalize_terminal_session_name(7, "  Build shell  "),
            "Build shell"
        );
        assert_eq!(normalize_terminal_session_name(7, "   "), "Session 7");
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn source_filters_and_page_windows_keep_results_bounded_and_stable() {
        let group = studio_app::RegisteredDocumentGroup {
            identity: "publication:acme|doc-17".into(),
            title: "Network Adapter Reference".into(),
            producer: "Acme Systems".into(),
            category: "Network".into(),
            architecture: Some("x86_64".into()),
            device_family: Some("Falcon".into()),
            sources: Vec::new(),
            revisions: Vec::new(),
            alternate_urls: Vec::new(),
            remote_revision: None,
            remote_revision_verified: false,
            revision_ordering: studio_app::RevisionOrdering::Unknown,
        };
        assert!(source_group_matches_filters(
            &group,
            "Acme Systems",
            "Network",
            "Falcon"
        ));
        assert!(!source_group_matches_filters(
            &group,
            "Other Vendor",
            "Network",
            "Falcon"
        ));
        assert!(!source_group_matches_filters(
            &group, "__all__", "Storage", "Falcon"
        ));
        assert_eq!(source_page_window(0, 0, 40), (0, 1, 0, 0));
        assert_eq!(source_page_window(101, 0, 40), (0, 3, 0, 40));
        assert_eq!(source_page_window(101, 2, 40), (2, 3, 80, 101));
        assert_eq!(source_page_window(101, 99, 40), (2, 3, 80, 101));
    }

    #[test]
    fn large_source_filter_result_matches_reference_and_has_stable_page_windows() {
        let groups = (0..10_000)
            .map(|index| studio_app::RegisteredDocumentGroup {
                identity: format!("doc-{index:05}"),
                title: format!("Document {index:05}"),
                producer: if index % 4 == 0 { "Acme" } else { "Other" }.into(),
                category: if index % 3 == 0 { "Network" } else { "Storage" }.into(),
                architecture: Some("x86_64".into()),
                device_family: Some(format!("Family {}", index % 20)),
                sources: Vec::new(),
                revisions: Vec::new(),
                alternate_urls: Vec::new(),
                remote_revision: None,
                remote_revision_verified: false,
                revision_ordering: studio_app::RevisionOrdering::Unknown,
            })
            .collect::<Vec<_>>();
        let summaries = (0..groups.len())
            .map(|_| SourceDocumentSummary {
                local_present: false,
                identity_match_available: true,
                has_update: false,
                has_problem: false,
                unverified: true,
                present_and_updated: false,
                local_presence_label: "Documento locale mancante",
                indexing_label: "Non indicizzato",
                local_revision_label: "Revisione locale ignota".into(),
                integrity_label: "Non determinabile".into(),
                remote_revision_label: "Revisione remota ignota".into(),
                update_label: "Verifica richiesta".into(),
            })
            .collect::<Vec<_>>();
        let key = SourceFilterKey {
            producer: "Acme".into(),
            category: "Network".into(),
            query: "Document".into(),
            status: SourceDocumentFilter::All,
            sort: SourceDocumentSort::CategoryProducerTitle,
        };
        let actual = filtered_source_group_indices(&groups, &summaries, &key);
        let expected = (0..groups.len())
            .filter(|index| index % 12 == 0)
            .collect::<Vec<_>>();
        assert_eq!(actual, expected);
        assert_eq!(actual.len(), 834);
        assert_eq!(source_page_window(actual.len(), 0, 40), (0, 21, 0, 40));
        assert_eq!(source_page_window(actual.len(), 20, 40), (20, 21, 800, 834));
    }

    #[test]
    fn scheduled_source_monitor_waits_until_the_configured_interval() {
        let now = Instant::now();
        let due = source_monitor_due(now, 24).expect("enabled schedule has a due time");
        assert!(due >= now + Duration::from_secs(24 * 60 * 60));
        assert!(source_monitor_due(now, 0).is_none());
    }

    #[test]
    fn source_state_filters_select_only_the_matching_document_state() {
        let summary = SourceDocumentSummary {
            local_present: false,
            identity_match_available: true,
            has_update: true,
            has_problem: false,
            unverified: true,
            present_and_updated: false,
            local_presence_label: "Documento locale mancante",
            indexing_label: "Non indicizzato",
            local_revision_label: "Revisione locale ignota".into(),
            integrity_label: "Non determinabile".into(),
            remote_revision_label: "Revisione remota ignota".into(),
            update_label: "Aggiornamento disponibile".into(),
        };
        assert!(source_status_filter_matches(
            SourceDocumentFilter::Missing,
            &summary
        ));
        assert!(source_status_filter_matches(
            SourceDocumentFilter::UpdatesAvailable,
            &summary
        ));
        assert!(source_status_filter_matches(
            SourceDocumentFilter::Unverified,
            &summary
        ));
        assert!(!source_status_filter_matches(
            SourceDocumentFilter::Problems,
            &summary
        ));
        assert!(!source_status_filter_matches(
            SourceDocumentFilter::PresentAndUpdated,
            &summary
        ));
    }

    #[test]
    fn catalog_candidate_filter_isolates_selected_producer_and_excludes_quarantine() {
        let candidate = |id: &str, catalog_id: &str, excluded: bool| CatalogCandidate {
            id: id.into(),
            catalog_id: catalog_id.into(),
            producer: catalog_id.into(),
            category: "CPU".into(),
            architecture: None,
            device_family: None,
            title: id.into(),
            classification: studio_app::CandidateClassification::TechnicalDocument,
            metadata_provenance: BTreeMap::new(),
            resource_kind: studio_app::CandidateResourceKind::DownloadableFile,
            logical_document_id: Some(id.into()),
            alternate_urls: vec![],
            excluded,
            publication_url: "https://example.invalid/doc.pdf".into(),
            download_url: Some("https://example.invalid/doc.pdf".into()),
            document_id: Some(id.into()),
            revision: Some("1".into()),
            publication_date: None,
            metadata_evidence_url: "https://example.invalid/doc.pdf".into(),
            last_seen_unix: 1,
            status: studio_app::CatalogMatchStatus::Unverified,
            local_paths: vec![],
            detail: String::new(),
        };
        let values = vec![
            candidate("amd", "amd", false),
            candidate("nvidia", "nvidia", false),
            candidate("excluded", "nvidia", true),
        ];
        assert_eq!(
            visible_catalog_candidates(&values, "nvidia")
                .iter()
                .map(|value| value.id.as_str())
                .collect::<Vec<_>>(),
            vec!["nvidia"]
        );
        assert_eq!(visible_catalog_candidates(&values, "__all__").len(), 2);
    }

    #[test]
    fn ai_context_excludes_obvious_secret_filenames() {
        assert!(ai_panel::sensitive_context_path(Path::new(".env.local")));
        assert!(ai_panel::sensitive_context_path(Path::new(
            "config/api-token.json"
        )));
        assert!(!ai_panel::sensitive_context_path(Path::new("src/main.rs")));
        assert!(ai_panel::contains_sensitive_marker(
            "-----BEGIN PRIVATE KEY-----"
        ));
        assert!(ai_panel::contains_sensitive_marker(
            "Authorization: Bearer abc"
        ));
        assert!(!ai_panel::contains_sensitive_marker("pub fn entry() {}"));
    }

    #[test]
    fn timestamps_are_rendered_as_readable_utc_dates() {
        assert_eq!(format_unix_timestamp(0), "1970-01-01 00:00 UTC");
        assert_eq!(format_unix_timestamp(1_700_000_000), "2023-11-14 22:13 UTC");
    }

    #[test]
    fn main_window_close_prompts_only_for_dirty_editor_documents() {
        let root =
            std::env::temp_dir().join(format!("specweave-close-policy-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("sample.rs");
        std::fs::write(&path, "fn main() {}\n").unwrap();
        let mut document = EditorDocument::open(path, PathBuf::from("sample.rs"), 1024).unwrap();
        assert!(!main_close_requires_confirmation(std::slice::from_ref(
            &document
        )));
        document.text.push_str("// unsaved\n");
        assert!(main_close_requires_confirmation(std::slice::from_ref(
            &document
        )));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn large_log_tail_is_bounded_and_starts_at_a_line_boundary() {
        let root = std::env::temp_dir().join(format!("specweave-log-tail-{}", std::process::id()));
        std::fs::write(&root, format!("{}\nlast line\n", "x".repeat(4096))).unwrap();
        let (tail, truncated) = read_log_tail(&root, 32).unwrap();
        assert!(truncated);
        assert!(tail.ends_with("last line\n"));
        assert!(tail.len() <= 32);
        let _ = std::fs::remove_file(root);
    }

    #[test]
    fn source_presence_checks_only_safe_paths_inside_the_synthetic_library() {
        let root =
            std::env::temp_dir().join(format!("specweave-source-presence-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("docs")).unwrap();
        std::fs::write(root.join("docs/manual.pdf"), b"synthetic fixture").unwrap();
        assert!(safe_local_file_exists(&root, "docs/manual.pdf"));
        assert!(!safe_local_file_exists(&root, "../outside.pdf"));
        assert!(!safe_local_file_exists(&root, "docs/missing.pdf"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn every_functional_tab_can_close_reopen_and_never_duplicate() {
        for pane in Pane::ALL {
            let mut dock = DockState::new(Pane::ALL.to_vec());
            let path = dock.find_tab(&pane).expect("initial tab exists");
            assert_eq!(dock.remove_tab(path), Some(pane));
            assert!(dock.find_tab(&pane).is_none());
            activate_or_reopen(&mut dock, pane);
            activate_or_reopen(&mut dock, pane);
            assert_eq!(
                dock.iter_all_tabs()
                    .filter(|(_, candidate)| **candidate == pane)
                    .count(),
                1
            );
        }
    }

    #[test]
    fn legacy_catalog_registry_is_copied_to_separate_path_without_changing_original() {
        let root = std::env::temp_dir().join(format!(
            "specweave-settings-migration-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let legacy = root.join("official-sources.json");
        let catalogs = root.join("official-catalogs.json");
        let bytes = br#"{"schema_version":1,"catalogs":[],"candidates":[],"reports":[]}"#;
        std::fs::write(&legacy, bytes).unwrap();
        let mut settings = UserSettings {
            source_registry_path: legacy.to_string_lossy().into_owned(),
            catalog_registry_path: catalogs.to_string_lossy().into_owned(),
            ..UserSettings::default()
        };
        migrate_legacy_registry_path(&mut settings).unwrap();
        assert_eq!(std::fs::read(&legacy).unwrap(), bytes);
        assert_eq!(std::fs::read(&catalogs).unwrap(), bytes);
        assert_eq!(
            settings.source_registry_path,
            root.join("official-source-registry.json").to_string_lossy()
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn malformed_legacy_registry_is_reported_and_preserved() {
        let root =
            std::env::temp_dir().join(format!("specweave-settings-invalid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let legacy = root.join("registry.json");
        let bytes = b"{truncated";
        std::fs::write(&legacy, bytes).unwrap();
        let mut settings = UserSettings {
            source_registry_path: legacy.to_string_lossy().into_owned(),
            catalog_registry_path: root.join("catalogs.json").to_string_lossy().into_owned(),
            ..UserSettings::default()
        };
        assert!(
            migrate_legacy_registry_path(&mut settings)
                .unwrap_err()
                .contains("preserved")
        );
        assert_eq!(std::fs::read(legacy).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn identical_preexisting_catalog_copy_makes_migration_idempotent() {
        let root = std::env::temp_dir().join(format!(
            "specweave-settings-identical-copy-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let legacy = root.join("legacy.json");
        let catalogs = root.join("official-catalogs.json");
        let bytes = br#"{"schema_version":1,"catalogs":[],"candidates":[],"reports":[]}"#;
        std::fs::write(&legacy, bytes).unwrap();
        std::fs::write(&catalogs, bytes).unwrap();
        let mut settings = UserSettings {
            source_registry_path: legacy.to_string_lossy().into_owned(),
            catalog_registry_path: catalogs.to_string_lossy().into_owned(),
            ..UserSettings::default()
        };
        migrate_legacy_registry_path(&mut settings).unwrap();
        assert_eq!(std::fs::read(&legacy).unwrap(), bytes);
        assert_eq!(std::fs::read(&catalogs).unwrap(), bytes);
        assert_eq!(
            settings.source_registry_path,
            root.join("official-source-registry.json").to_string_lossy()
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn identical_registry_paths_are_rejected_before_any_write() {
        let root = std::env::temp_dir().join(format!(
            "specweave-settings-path-collision-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let registry = root.join("shared.json");
        let bytes = br#"{"schema_version":1,"catalogs":[],"candidates":[],"reports":[]}"#;
        std::fs::write(&registry, bytes).unwrap();
        let mut settings = UserSettings {
            source_registry_path: registry.to_string_lossy().into_owned(),
            catalog_registry_path: registry.to_string_lossy().into_owned(),
            ..UserSettings::default()
        };
        assert!(
            migrate_legacy_registry_path(&mut settings)
                .unwrap_err()
                .contains("same file")
        );
        assert_eq!(std::fs::read(registry).unwrap(), bytes);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn answer_markers_render_as_human_readable_stable_references() {
        let citation = studio_ai::ValidatedCitation {
            citation_id: "ctx-1".into(),
            validation_scope: studio_ai::CitationValidationScope::ContextIdentifierOnly,
            stable_label: "sw:doc/page/7".into(),
            title: "Architecture Manual".into(),
            producer: Some("Example".into()),
            architecture: Some("x86-64".into()),
            revision: Some("2.1".into()),
            sha256: Some("a".repeat(64)),
            workspace_id: None,
            path: "manual.pdf".into(),
            locator: "page:7".into(),
            section: Some("Interrupts".into()),
            excerpt: "verified fixture excerpt".into(),
            physical_page: Some(7),
            printed_page: Some("5-12".into()),
            commit_sha: None,
            line_start: None,
            line_end: None,
        };
        let displayed =
            ai_panel::render_verified_citation_labels("Fact [[cite:ctx-1]].", &[citation]);
        assert!(displayed.contains("Architecture Manual"));
        assert!(displayed.contains("2.1"));
        assert!(displayed.contains("p. 7"));
        assert!(displayed.contains("sw:doc/page/7"));
        assert!(!displayed.contains("[[cite:"));
    }

    #[test]
    fn pane_layout_persists_open_tabs_in_order_and_reset_restores_all() {
        let mut dock = DockState::new(vec![Pane::Editor, Pane::Workspace]);
        let layout = persisted_panes(&dock);
        assert_eq!(layout, vec![Pane::Editor, Pane::Workspace]);
        assert_eq!(
            DockState::new(layout.clone())
                .iter_all_tabs()
                .map(|(_, pane)| *pane)
                .collect::<Vec<_>>(),
            layout
        );
        dock = DockState::new(Pane::DEFAULT_LAYOUT.to_vec());
        assert_eq!(persisted_panes(&dock), Pane::DEFAULT_LAYOUT);
    }

    #[test]
    fn dock_tree_round_trips_through_serde_json() {
        let dock = DockState::new(vec![Pane::Editor, Pane::Reader, Pane::Workspace]);
        let encoded = serde_json::to_value(&dock).expect("dock state serializes");
        let restored: DockState<Pane> =
            serde_json::from_value(normalize_dock_state(encoded)).expect("dock state restores");
        assert_eq!(
            persisted_panes(&restored),
            vec![Pane::Editor, Pane::Reader, Pane::Workspace]
        );
    }

    #[test]
    fn syntect_recognizes_supported_editor_languages() {
        let syntaxes = editor_syntaxes();
        for extension in [
            "rs", "c", "cpp", "s", "py", "json", "toml", "ps1", "xml", "md",
        ] {
            assert!(
                syntaxes.find_syntax_by_extension(extension).is_some(),
                "missing syntax for {extension}"
            );
        }
    }

    #[test]
    fn functional_tab_registry_has_no_duplicate_ids() {
        let mut sorted = Pane::ALL.to_vec();
        sorted.sort_by_key(|pane| format!("{pane:?}"));
        sorted.dedup();
        assert_eq!(sorted.len(), Pane::ALL.len());
        assert_eq!(Pane::ALL.len(), 13);
    }

    #[test]
    fn appearance_preferences_round_trip_and_old_settings_get_defaults() {
        let settings = UserSettings {
            ui_scale_percent: 175,
            font_size: 24,
            editor_font_size: 19,
            reader_font_size: 22,
            high_contrast: true,
            large_controls: true,
            pdf_zoom: 2.0,
            pdf_last_pages: BTreeMap::from([("doc-1".into(), 17)]),
            ..UserSettings::default()
        };
        let encoded = serde_json::to_vec(&settings).unwrap();
        let decoded: UserSettings = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.ui_scale_percent, 175);
        assert_eq!(decoded.font_size, 24);
        assert_eq!(decoded.editor_font_size, 19);
        assert_eq!(decoded.reader_font_size, 22);
        assert!(decoded.high_contrast);
        assert!(decoded.large_controls);
        assert_eq!(decoded.pdf_zoom, 2.0);
        assert_eq!(decoded.pdf_last_pages.get("doc-1"), Some(&17));

        let old_settings = serde_json::json!({
            "database_path": "db.sqlite3",
            "library_root": "library",
            "workspace_path": "workspace",
            "excluded_directories": ".git",
            "excluded_extensions": "exe",
            "max_text_bytes": 1024
        });
        let decoded: UserSettings = serde_json::from_value(old_settings).unwrap();
        assert_eq!(
            decoded.schema_version, 0,
            "legacy settings are identifiable for migration"
        );
        assert!(!decoded.catalog_registry_path.is_empty());
        assert_eq!(decoded.ui_scale_percent, 100);
        assert_eq!(decoded.font_size, 16);
        assert_eq!(decoded.editor_font_size, 15);
        assert_eq!(decoded.reader_font_size, 17);
        assert!(!decoded.high_contrast);
        assert!(!decoded.large_controls);
        assert_eq!(decoded.pdf_zoom, 1.0);
        assert!(decoded.pdf_last_pages.is_empty());
    }

    #[test]
    fn pdf_zoom_presets_and_physical_pixel_render_width_are_bounded() {
        assert_eq!(PDF_ZOOM_PRESETS, [50, 75, 100, 125, 150, 200, 300, 400]);
        assert_eq!(pdf_render_width(800.0, 1.0), 800);
        assert_eq!(pdf_render_width(800.0, 2.0), 1600);
        assert_eq!(pdf_render_width(4000.0, 2.0), MAX_PAGE_WIDTH);
    }
}
