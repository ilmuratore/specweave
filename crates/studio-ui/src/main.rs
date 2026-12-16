use eframe::egui;
use egui_dock::{DockArea, DockState, TabViewer};
use serde::{Deserialize, Serialize};
use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread,
};
use studio_app::{
    CancellationToken, DEFAULT_MAX_TEXT_BYTES, IndexOperationReport, IndexProgress,
    InventorySummary, ScanConfig, SearchHit, StudioApplication, WorkspaceStatus,
};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Pane {
    Dashboard,
    Library,
    Search,
    Reader,
    Archives,
    Workspace,
    Tasks,
    Settings,
}

impl Pane {
    const ALL: [Self; 8] = [
        Self::Dashboard,
        Self::Library,
        Self::Search,
        Self::Reader,
        Self::Archives,
        Self::Workspace,
        Self::Tasks,
        Self::Settings,
    ];

    fn title(self, english: bool) -> &'static str {
        match (self, english) {
            (Self::Dashboard, false) => "Panoramica",
            (Self::Library, false) => "Biblioteca",
            (Self::Search, false) => "Ricerca",
            (Self::Reader, false) => "Lettore",
            (Self::Archives, false) => "Archivi",
            (Self::Workspace, false) => "Workspace",
            (Self::Tasks, false) => "Attivita",
            (Self::Settings, false) => "Impostazioni",
            (Self::Dashboard, true) => "Dashboard",
            (Self::Library, true) => "Library",
            (Self::Search, true) => "Search",
            (Self::Reader, true) => "Reader",
            (Self::Archives, true) => "Archives",
            (Self::Workspace, true) => "Workspace",
            (Self::Tasks, true) => "Tasks",
            (Self::Settings, true) => "Settings",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct UserSettings {
    database_path: String,
    library_root: String,
    workspace_path: String,
    #[serde(default = "default_max_text_bytes")]
    max_text_bytes: u64,
}

fn default_max_text_bytes() -> u64 {
    DEFAULT_MAX_TEXT_BYTES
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
            max_text_bytes: DEFAULT_MAX_TEXT_BYTES,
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
            },
            dock: DockState::new(Pane::ALL.to_vec()),
        };
        app.state.load_settings();
        app.state.connect_database();
        app
    }

    fn nav(&mut self, pane: Pane) {
        if let Some(path) = self.dock.find_tab(&pane) {
            let _ = self.dock.set_active_tab(path);
        }
    }
}

impl StudioState {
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
        match application.search(&self.query, 100) {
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
        if self.scan_receiver.is_some() {
            return;
        }
        if self.application.is_none() {
            self.scan_error =
                Some("Connect a valid native Studio database before indexing.".into());
            return;
        }
        let root = PathBuf::from(&self.settings.library_root);
        let cache = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."))
            .join("data/cache/library-scan.json");
        let mut config = ScanConfig::new(root, cache);
        config.max_text_bytes = self.settings.max_text_bytes;
        let database_path = PathBuf::from(&self.settings.database_path);
        let library_id = "local-library".to_owned();
        let cancellation = CancellationToken::default();
        let worker_token = cancellation.clone();
        let (sender, receiver) = mpsc::channel();
        let worker = thread::Builder::new()
            .name("specweave-library-indexer".into())
            .spawn(move || {
                let report = StudioApplication::connect(&database_path)
                    .and_then(|application| {
                        application.index_library(&config, &library_id, &worker_token, |progress| {
                            if sender
                                .send(ScanMessage {
                                    progress: Some(progress),
                                    report: None,
                                })
                                .is_err()
                            {
                                worker_token.cancel();
                            }
                        })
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

    fn top_bar(&mut self, root_ui: &mut egui::Ui) {
        egui::Panel::top("global-toolbar").show(root_ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("SpecWeave");
                ui.separator();
                ui.label("Database");
                ui.add_sized(
                    [300.0, 26.0],
                    egui::TextEdit::singleline(&mut self.settings.database_path),
                );
                if ui
                    .button(if self.english { "Connect" } else { "Connetti" })
                    .clicked()
                {
                    self.connect_database();
                }
                ui.separator();
                ui.label(if self.english {
                    "Global search"
                } else {
                    "Ricerca globale"
                });
                let response =
                    ui.add_sized([280.0, 26.0], egui::TextEdit::singleline(&mut self.query));
                if ui.button("Search").clicked()
                    || (response.lost_focus()
                        && ui.input(|input| input.key_pressed(egui::Key::Enter)))
                {
                    self.run_search();
                }
                ui.separator();
                if ui.button(if self.english { "EN" } else { "IT" }).clicked() {
                    self.english = !self.english;
                }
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
            });
        });
    }
}

impl eframe::App for StudioApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let context = ui.ctx().clone();
        self.state.poll_scan(&context);
        self.state.top_bar(ui);
        egui::Panel::left("navigation")
            .resizable(true)
            .default_size(190.0)
            .show(ui, |ui| {
                ui.add_space(8.0);
                ui.label(egui::RichText::new("STUDIO").small().strong());
                for pane in Pane::ALL {
                    if ui
                        .selectable_label(false, pane.title(self.state.english))
                        .clicked()
                    {
                        self.nav(pane);
                    }
                }
                ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
                    ui.label("0.1.0-alpha - local-first");
                });
            });
        egui::CentralPanel::default().show(ui, |ui| {
            let StudioApp { dock, state } = self;
            let mut viewer = StudioTabViewer { state };
            DockArea::new(dock).show_inside(ui, &mut viewer);
        });
    }
}

struct StudioTabViewer<'a> {
    state: &'a mut StudioState,
}

impl TabViewer for StudioTabViewer<'_> {
    type Tab = Pane;

    fn id(&mut self, tab: &mut Self::Tab) -> egui::Id {
        egui::Id::unique(tab)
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
            Pane::Tasks => self.tasks(ui),
            Pane::Settings => self.settings(ui),
        }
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
        match application.documents(500, 0) {
            Ok(documents) => {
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
                                for value in [
                                    document.title,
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
                let label = format!("{}  |  {}  |  {}", hit.title, hit.locator, hit.stable_label);
                if ui
                    .selectable_label(
                        self.state
                            .selected
                            .as_ref()
                            .is_some_and(|item| item.stable_label == hit.stable_label),
                        label,
                    )
                    .clicked()
                {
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
        let Some(hit) = &self.state.selected else {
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
        if let Some(application) = &self.state.application {
            match application.resolve_label(&hit.stable_label) {
                Ok(Some(document)) => {
                    ui.label(format!("{} - {:?}", document.locator, document.pages));
                    egui::ScrollArea::both().show(ui, |ui| {
                        ui.label(document.excerpt);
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
        ui.horizontal(|ui| {
            ui.add_sized(
                [500.0, 26.0],
                egui::TextEdit::singleline(&mut self.state.settings.workspace_path),
            );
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
        if !Path::new(&self.state.settings.database_path).exists()
            && ui
                .button(if self.state.english {
                    "Initialize clean database"
                } else {
                    "Inizializza database pulito"
                })
                .clicked()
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

fn path_setting(ui: &mut egui::Ui, label: &str, value: &mut String) {
    ui.horizontal(|ui| {
        ui.label(label);
        ui.add_sized([520.0, 26.0], egui::TextEdit::singleline(value));
    });
}
