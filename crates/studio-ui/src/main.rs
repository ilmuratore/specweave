use eframe::egui;
use egui_dock::{DockArea, DockState, TabViewer};
use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    sync::Arc,
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};
use studio_app::{
    CancellationToken, DEFAULT_MAX_TEXT_BYTES, IndexOperationReport, IndexProgress,
    InventorySummary, OfficialSource, ScanConfig, SearchHit, SourceScope, SourceStatus,
    StudioApplication, WorkspaceStatus,
};
use studio_editor::{DEFAULT_MAX_EDITOR_BYTES, EditorDocument, LineEnding};
mod menu_bar;
mod workspace_tree;
use menu_bar::MenuAction;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
enum Pane {
    Dashboard,
    Library,
    Search,
    Reader,
    Archives,
    Workspace,
    Editor,
    Tasks,
    Settings,
    Sources,
}

impl Pane {
    const ALL: [Self; 10] = [
        Self::Dashboard,
        Self::Library,
        Self::Search,
        Self::Reader,
        Self::Archives,
        Self::Workspace,
        Self::Editor,
        Self::Tasks,
        Self::Settings,
        Self::Sources,
    ];
    const DEFAULT_LAYOUT: [Self; 1] = [Self::Editor];

    fn title(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Dashboard, false) => "Panoramica",
            (Self::Library, false) => "Biblioteca",
            (Self::Search, false) => "Ricerca",
            (Self::Reader, false) => "Lettore",
            (Self::Archives, false) => "Archivi",
            (Self::Workspace, false) => "Workspace",
            (Self::Editor, false) => "Editor",
            (Self::Tasks, false) => "Attivita",
            (Self::Settings, false) => "Impostazioni",
            (Self::Sources, false) => "Fonti ufficiali",
            (Self::Dashboard, true) => "Dashboard",
            (Self::Library, true) => "Library",
            (Self::Search, true) => "Search",
            (Self::Reader, true) => "Reader",
            (Self::Archives, true) => "Archives",
            (Self::Workspace, true) => "Workspace",
            (Self::Editor, true) => "Editor",
            (Self::Tasks, true) => "Tasks",
            (Self::Settings, true) => "Settings",
            (Self::Sources, true) => "Sources",
        }
    }

    fn from_id(id: &str) -> Option<Self> {
        Some(match id {
            "Dashboard" => Self::Dashboard,
            "Library" => Self::Library,
            "Search" => Self::Search,
            "Reader" => Self::Reader,
            "Archives" => Self::Archives,
            "Workspace" => Self::Workspace,
            "Editor" => Self::Editor,
            "Tasks" => Self::Tasks,
            "Settings" => Self::Settings,
            "Sources" => Self::Sources,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EditorCommand {
    Find,
    Replace,
    GoToLine,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UserSettings {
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
                .join("config/official-sources.json")
                .to_string_lossy()
                .into_owned(),
            workspace_tree_expanded: Vec::new(),
            workspace_tree_selected: None,
            ui_scale_percent: default_ui_scale(),
            font_size: default_font_size(),
            editor_font_size: default_editor_font_size(),
            reader_font_size: default_reader_font_size(),
            high_contrast: false,
        }
    }
}

struct ScanMessage {
    progress: Option<IndexProgress>,
    report: Option<Result<IndexOperationReport, String>>,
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
    open_file_dialog: bool,
    open_file_path: String,
    about_dialog: bool,
    editor_focus: Option<EditorCommand>,
    font_size_applied: u16,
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
                open_file_dialog: false,
                open_file_path: String::new(),
                about_dialog: false,
                editor_focus: None,
                font_size_applied: default_font_size(),
            },
            dock: DockState::new(Pane::DEFAULT_LAYOUT.to_vec()),
        };
        app.state.load_settings();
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
        activate_or_reopen(&mut self.dock, pane);
    }

    fn restore_layout(&mut self) {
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

fn configured_extensions(value: &str) -> Vec<String> {
    value
        .split(',')
        .map(str::trim)
        .filter(|extension| !extension.is_empty())
        .map(|extension| extension.trim_start_matches('.').to_ascii_lowercase())
        .collect()
}

impl StudioState {
    fn open_editor_file(&mut self, relative: &Path) {
        if let Some(index) = self
            .editor_documents
            .iter()
            .position(|document| document.relative_path == relative)
        {
            self.active_editor = Some(index);
            self.requested_pane = Some(Pane::Editor);
            return;
        }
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

    fn top_bar(&mut self, root_ui: &mut egui::Ui) -> Vec<MenuAction> {
        let mut actions = Vec::new();
        egui::Panel::top("ide-menu-bar")
            .show(root_ui, |ui| actions = menu_bar::show(ui, self.english));
        egui::Panel::top("global-toolbar").show(root_ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("SpecWeave");
                ui.separator();
                ui.label(if self.english { "Search" } else { "Ricerca" });
                let response =
                    ui.add_sized([360.0, 25.0], egui::TextEdit::singleline(&mut self.query));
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
        let zoom_in =
            context.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Plus));
        let zoom_out =
            context.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Minus));
        let zoom_reset =
            context.input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Num0));
        if zoom_in {
            self.handle_menu_action(MenuAction::ZoomIn);
        }
        if zoom_out {
            self.handle_menu_action(MenuAction::ZoomOut);
        }
        if zoom_reset {
            self.handle_menu_action(MenuAction::ZoomReset);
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
        context.set_style_of(theme, style);
        self.state.poll_scan(&context);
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
            .default_size(52.0)
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(6.0);
                for (pane, icon) in Pane::ALL
                    .into_iter()
                    .zip(["⌂", "▤", "⌕", "▧", "▣", "W", "</>", "◷", "⚙", "↗"])
                {
                    if ui
                        .add_sized([34.0, 34.0], egui::Button::new(icon))
                        .on_hover_text(pane.title(self.state.english))
                        .clicked()
                    {
                        self.nav(pane);
                    }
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
        if let Some(application) = &self.state.application {
            match application.resolve_label(&hit.stable_label) {
                Ok(Some(document)) => {
                    ui.label(format!("{} - {:?}", document.locator, document.pages));
                    egui::ScrollArea::both().show(ui, |ui| {
                        ui.label(
                            egui::RichText::new(document.excerpt)
                                .size(f32::from(self.state.settings.reader_font_size)),
                        );
                    });
                    let _ = match application.resolve_source_path(
                        &document.metadata.id,
                        Path::new(&self.state.settings.library_root),
                    ) {
                        Ok(Some(path)) => ui.monospace(format!("Source: {}", path.display())),
                        Ok(None) => {
                            ui.weak("Source file is not present in the selected library root.")
                        }
                        Err(error) => ui.colored_label(egui::Color32::LIGHT_RED, error.to_string()),
                    };
                }
                Ok(None) => {
                    ui.label("Riferimento persistente non risolto nel database.");
                }
                Err(error) => {
                    ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
                }
            }
        }
        if hit.path.to_ascii_lowercase().ends_with(".pdf") {
            ui.weak(if self.state.english { "PDF page text is shown when indexed. Graphical PDF rendering is not connected in this build." } else { "Mostra il testo PDF indicizzato. Il rendering grafico PDF non e collegato in questa build." });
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
    }
    fn editor(&mut self, ui: &mut egui::Ui) {
        ui.heading(if self.state.english {
            "Code editor"
        } else {
            "Editor di codice"
        });
        if let Some(error) = &self.state.editor_error {
            ui.colored_label(egui::Color32::LIGHT_RED, error);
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
            ui.add_sized(
                [150.0, 24.0],
                egui::TextEdit::singleline(&mut self.state.editor_find),
            );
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
                            ui.monospace(
                                egui::RichText::new(line.to_string()).color(egui::Color32::GRAY),
                            );
                        }
                    });
                    let mut layouter = syntax_layouter(document.language.clone(), editor_font_size);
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
        ui.heading(if self.state.english {
            "Official sources and updates"
        } else {
            "Fonti ufficiali e aggiornamenti"
        });
        ui.label(if self.state.english { "HTTPS verification and downloading are UNSUPPORTED in this build because no HTTP/TLS client is available in the locked vendor set. Registered sources remain UNVERIFIED." } else { "Verifica HTTPS e download UNSUPPORTED in questa build: il vendor bloccato non contiene un client HTTP/TLS. Le fonti registrate restano UNVERIFIED." });
        path_setting(
            ui,
            if self.state.english {
                "Registry"
            } else {
                "Registro"
            },
            &mut self.state.settings.source_registry_path,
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
                category: self.state.source_category.trim().to_owned(),
                architecture: self.state.source_architecture.trim().to_owned(),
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
            .button(if self.state.english {
                "Stage candidate for selected source"
            } else {
                "Prepara candidato per la fonte"
            })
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
            self.state.source_message = Some(
                match StudioApplication::check_official_source(
                    &self.state.settings.source_registry_path,
                    self.state.source_id.trim(),
                ) {
                    Ok(()) => "Source check recorded.".into(),
                    Err(error) => error.to_string(),
                },
            );
        }
        if let Some(message) = &self.state.source_message {
            ui.label(message);
        }
        ui.separator();
        match StudioApplication::official_sources(&self.state.settings.source_registry_path) {
            Ok(sources) => {
                for source in sources {
                    ui.group(|ui| {
                        ui.strong(format!("{} — {}", source.producer, source.id));
                        ui.label(format!(
                            "{} / {} · authenticity {:?} · updates {:?}",
                            source.category,
                            source.architecture,
                            source.authenticity_status,
                            source.update_status
                        ));
                        ui.hyperlink_to(&source.publication_url, &source.publication_url);
                        if let Some(revision) = &source.revision {
                            ui.label(format!("Revision: {revision}"));
                        }
                        if let Some(hash) = &source.sha256 {
                            ui.monospace(format!("SHA256 {hash}"));
                        }
                        if let Some(error) = &source.last_error {
                            ui.weak(error);
                        }
                    });
                }
            }
            Err(error) => {
                ui.colored_label(egui::Color32::LIGHT_RED, error.to_string());
            }
        }
        ui.weak("Automatic scheduling, official portal discovery, HTTPS checks/downloads, validated revision activation, reversible DB switching, and notifications are not implemented. Local staging never asserts authenticity.");
    }

    fn settings(&mut self, ui: &mut egui::Ui) {
        ui.heading(if self.state.english {
            "Portable settings"
        } else {
            "Impostazioni portable"
        });
        ui.label(if self.state.english {
            "Paths are local and editable; no system directory is imposed."
        } else {
            "I percorsi sono locali e modificabili; non e imposta una cartella di sistema."
        });
        path_setting(
            ui,
            if self.state.english {
                "Library"
            } else {
                "Biblioteca"
            },
            &mut self.state.settings.library_root,
        );
        path_setting(ui, "Database", &mut self.state.settings.database_path);
        path_setting(ui, "Workspace", &mut self.state.settings.workspace_path);
        ui.horizontal(|ui| {
            if ui
                .button(if self.state.english {
                    "Connect database"
                } else {
                    "Connetti database"
                })
                .clicked()
            {
                self.state.connect_database();
            }
            if ui
                .button(if self.state.english {
                    "Initialize clean database"
                } else {
                    "Inizializza database pulito"
                })
                .clicked()
                && !Path::new(&self.state.settings.database_path).exists()
            {
                match StudioApplication::initialize(&self.state.settings.database_path) {
                    Ok(application) => {
                        self.state.application = Some(application);
                        self.state.database_summary = self
                            .state
                            .application
                            .as_ref()
                            .and_then(|app| app.statistics().ok());
                        self.state.database_error = None;
                        self.state.results.clear();
                        self.state.selected = None;
                    }
                    Err(error) => self.state.database_error = Some(error.to_string()),
                }
            }
        });
        path_setting(
            ui,
            if self.state.english {
                "Excluded directory names (comma separated)"
            } else {
                "Directory escluse (separate da virgola)"
            },
            &mut self.state.settings.excluded_directories,
        );
        path_setting(
            ui,
            if self.state.english {
                "Excluded binary extensions"
            } else {
                "Estensioni binarie escluse"
            },
            &mut self.state.settings.excluded_extensions,
        );
        ui.horizontal(|ui| {
            ui.label(if self.state.english {
                "Maximum parser input (bytes)"
            } else {
                "Limite input parser (byte)"
            });
            ui.add(
                egui::DragValue::new(&mut self.state.settings.max_text_bytes)
                    .range(1..=1_073_741_824),
            );
        });
        if ui
            .button(if self.state.english {
                "Save settings"
            } else {
                "Salva impostazioni"
            })
            .clicked()
        {
            self.state.save_settings();
        }
        if let Some(message) = &self.state.settings_message {
            ui.label(message);
        }
        ui.separator();
        ui.heading(if self.state.english {
            "Appearance and accessibility"
        } else {
            "Aspetto e accessibilità"
        });
        ui.horizontal(|ui| {
            ui.label(if self.state.english {
                "Interface scale"
            } else {
                "Scala interfaccia"
            });
            egui::ComboBox::from_id_salt("ui-scale")
                .selected_text(format!("{}%", self.state.settings.ui_scale_percent))
                .show_ui(ui, |ui| {
                    for scale in [100, 125, 150, 175, 200] {
                        ui.selectable_value(
                            &mut self.state.settings.ui_scale_percent,
                            scale,
                            format!("{scale}%"),
                        );
                    }
                });
        });
        ui.add(
            egui::Slider::new(&mut self.state.settings.font_size, 12..=32).text(
                if self.state.english {
                    "Interface font"
                } else {
                    "Carattere interfaccia"
                },
            ),
        );
        ui.add(
            egui::Slider::new(&mut self.state.settings.editor_font_size, 10..=32).text(
                if self.state.english {
                    "Editor font"
                } else {
                    "Carattere editor"
                },
            ),
        );
        ui.add(
            egui::Slider::new(&mut self.state.settings.reader_font_size, 10..=36).text(
                if self.state.english {
                    "Reader font"
                } else {
                    "Carattere lettore"
                },
            ),
        );
        ui.checkbox(
            &mut self.state.settings.high_contrast,
            if self.state.english {
                "High contrast text"
            } else {
                "Testo ad alto contrasto"
            },
        );
        if ui
            .button(if self.state.english {
                "Reset appearance"
            } else {
                "Ripristina aspetto"
            })
            .clicked()
        {
            self.state.settings.ui_scale_percent = default_ui_scale();
            self.state.settings.font_size = default_font_size();
            self.state.settings.editor_font_size = default_editor_font_size();
            self.state.settings.reader_font_size = default_reader_font_size();
            self.state.settings.high_contrast = false;
        }
        ui.separator();
        ui.label(if self.state.english {
            "Parser states"
        } else {
            "Stati parser"
        });
        ui.label("PDF: text parsing available; graphical rendering NOT CONNECTED. ZIP: bounded member text parsing; nested archives PARTIAL. XLSX: values and formulas, no formula recalculation.");
    }
}

fn metric(ui: &mut egui::Ui, label: &str, value: String) {
    egui::Frame::group(ui.style()).show(ui, |ui| {
        ui.label(egui::RichText::new(value).size(24.0).strong());
        ui.label(label);
    });
}

fn syntax_layouter(
    language: String,
    font_size: f32,
) -> impl FnMut(&egui::Ui, &dyn egui::TextBuffer, f32) -> Arc<egui::Galley> {
    move |ui, buffer, wrap_width| {
        let text = buffer.as_str();
        let mut job = egui::text::LayoutJob::default();
        let normal = egui::TextFormat {
            font_id: egui::FontId::monospace(font_size),
            color: ui.visuals().text_color(),
            ..Default::default()
        };
        for line in text.split_inclusive('\n') {
            let trimmed = line.trim_start();
            let markdown = matches!(language.as_str(), "md" | "markdown")
                && (trimmed.starts_with('#') || trimmed.starts_with("```"));
            let comment = (matches!(
                language.as_str(),
                "rs" | "c" | "h" | "cpp" | "js" | "ts" | "java" | "go" | "cs"
            ) && trimmed.starts_with("//"))
                || (matches!(language.as_str(), "toml" | "py" | "sh" | "yaml" | "yml")
                    && trimmed.starts_with('#'))
                || (matches!(language.as_str(), "html" | "xml") && trimmed.starts_with("<!--"));
            if markdown || comment {
                let mut format = normal.clone();
                format.color = if markdown {
                    egui::Color32::from_rgb(90, 170, 245)
                } else {
                    egui::Color32::from_rgb(120, 180, 125)
                };
                format.italics = comment;
                job.append(line, 0.0, format);
                continue;
            }
            let chars: Vec<(usize, char)> = line.char_indices().collect();
            let mut cursor = 0;
            while cursor < chars.len() {
                let start = chars[cursor].0;
                let ch = chars[cursor].1;
                let mut end_index = cursor + 1;
                let color = if ch == '"' || ch == '\'' {
                    while end_index < chars.len() {
                        if chars[end_index].1 == ch && chars[end_index - 1].1 != '\\' {
                            end_index += 1;
                            break;
                        }
                        end_index += 1;
                    }
                    egui::Color32::from_rgb(225, 175, 105)
                } else if ch.is_alphanumeric() || ch == '_' {
                    while end_index < chars.len()
                        && (chars[end_index].1.is_alphanumeric() || chars[end_index].1 == '_')
                    {
                        end_index += 1;
                    }
                    let token_end = chars
                        .get(end_index)
                        .map(|(index, _)| *index)
                        .unwrap_or(line.len());
                    let token = &line[start..token_end];
                    if matches!(
                        token,
                        "fn" | "pub"
                            | "let"
                            | "mut"
                            | "struct"
                            | "enum"
                            | "impl"
                            | "trait"
                            | "use"
                            | "mod"
                            | "const"
                            | "static"
                            | "async"
                            | "await"
                            | "return"
                            | "true"
                            | "false"
                            | "self"
                            | "Self"
                            | "if"
                            | "else"
                            | "match"
                            | "for"
                            | "while"
                            | "loop"
                            | "where"
                            | "type"
                            | "ref"
                            | "move"
                            | "as"
                    ) {
                        egui::Color32::from_rgb(195, 145, 245)
                    } else if token.chars().all(|c| c.is_ascii_digit()) {
                        egui::Color32::from_rgb(125, 185, 225)
                    } else {
                        normal.color
                    }
                } else {
                    normal.color
                };
                let end = chars
                    .get(end_index)
                    .map(|(index, _)| *index)
                    .unwrap_or(line.len());
                let mut format = normal.clone();
                format.color = color;
                job.append(&line[start..end], 0.0, format);
                cursor = end_index;
            }
        }
        job.wrap.max_width = wrap_width;
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    }
}

fn path_setting(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add_sized([520.0, 26.0], egui::TextEdit::singleline(value));
    });
}

#[cfg(test)]
mod docking_tests {
    use super::*;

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
    fn functional_tab_registry_has_no_duplicate_ids() {
        let mut sorted = Pane::ALL.to_vec();
        sorted.sort_by_key(|pane| format!("{pane:?}"));
        sorted.dedup();
        assert_eq!(sorted.len(), Pane::ALL.len());
        assert_eq!(Pane::ALL.len(), 10);
    }

    #[test]
    fn appearance_preferences_round_trip_and_old_settings_get_defaults() {
        let settings = UserSettings {
            ui_scale_percent: 175,
            font_size: 24,
            editor_font_size: 19,
            reader_font_size: 22,
            high_contrast: true,
            ..UserSettings::default()
        };
        let encoded = serde_json::to_vec(&settings).unwrap();
        let decoded: UserSettings = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.ui_scale_percent, 175);
        assert_eq!(decoded.font_size, 24);
        assert_eq!(decoded.editor_font_size, 19);
        assert_eq!(decoded.reader_font_size, 22);
        assert!(decoded.high_contrast);

        let old_settings = serde_json::json!({
            "database_path": "db.sqlite3",
            "library_root": "library",
            "workspace_path": "workspace",
            "excluded_directories": ".git",
            "excluded_extensions": "exe",
            "max_text_bytes": 1024
        });
        let decoded: UserSettings = serde_json::from_value(old_settings).unwrap();
        assert_eq!(decoded.ui_scale_percent, 100);
        assert_eq!(decoded.font_size, 16);
        assert_eq!(decoded.editor_font_size, 15);
        assert_eq!(decoded.reader_font_size, 17);
        assert!(!decoded.high_contrast);
    }
}
