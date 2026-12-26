use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result, anyhow};
use fs::Fs;
use futures::{
    FutureExt as _, StreamExt as _,
    channel::{mpsc, oneshot},
};
use gpui::{
    App, AppContext as _, Context, Entity, Global, PathPromptOptions, SharedString, Task,
    TaskExt as _,
};
use settings::{Settings as _, SettingsStore};
use specweave_docs::{
    Bookmark, Facets, Index, IndexStatus, IndexedDocument, IndexedPage, Library, Mirror, PdfEngine,
    RenderedPage, SearchHit, SearchQuery, UpdateProgress, UpdateReport, VectorProgress,
    llm::{EMBEDDER, LocalModels, MODELS_MISSING, models_directory, quantize},
    tools::{self, Language},
};
use util::ResultExt as _;

use crate::DocsSettings;

const INDEX_FILE: &str = "index.db";

/// The documentation library shared by every window: its index, the PDFium engine and the
/// state of the index update.
pub struct DocsStore {
    library_root: Option<PathBuf>,
    index_path: PathBuf,
    /// The one PDFium instance of the process, or why it could not be loaded.
    engine: std::result::Result<Arc<PdfEngine>, SharedString>,
    reader: Option<Arc<Mutex<Index>>>,
    library: Option<Arc<Library>>,
    state: IndexingState,
    status: IndexStatus,
    facets: Facets,
    last_report: Option<UpdateReport>,
    error: Option<SharedString>,
    cancel: Arc<AtomicBool>,
    indexing: Option<Task<()>>,
    /// The local models of `docs_extract` for the built-in agent, also used to prepare the
    /// search by meaning.
    models: Arc<Mutex<LocalModels>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum IndexingState {
    Idle,
    Loading,
    Indexing(UpdateProgress),
    /// Giving vectors to the paragraphs, for the search by meaning.
    Embedding(VectorProgress),
}

/// How an update of the index goes on.
enum Progress {
    Documents(UpdateProgress),
    Vectors(VectorProgress),
}

struct GlobalDocsStore(Entity<DocsStore>);

impl Global for GlobalDocsStore {}

pub(crate) fn init(cx: &mut App) {
    init_with_index(paths::data_dir().join("docs").join(INDEX_FILE), cx);
}

fn init_with_index(index_path: PathBuf, cx: &mut App) {
    let store = cx.new(|cx| {
        let mut store = DocsStore {
            library_root: DocsSettings::get_global(cx).library.clone(),
            models: Arc::new(Mutex::new(LocalModels::new(models_directory(&index_path)))),
            index_path,
            engine: pdf_engine(),
            reader: None,
            library: None,
            state: IndexingState::Idle,
            status: IndexStatus::default(),
            facets: Facets::default(),
            last_report: None,
            error: None,
            cancel: Arc::new(AtomicBool::new(false)),
            indexing: None,
        };
        cx.observe_global::<SettingsStore>(|store: &mut DocsStore, cx| {
            let library_root = DocsSettings::get_global(cx).library.clone();
            if library_root != store.library_root {
                store.library_root = library_root;
                store.reindex(cx);
            }
        })
        .detach();
        store.reindex(cx);
        store
    });
    cx.set_global(GlobalDocsStore(store));
}

/// Asks for the library folder and saves it in the user settings.
pub(crate) fn choose_library(fs: Arc<dyn Fs>, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose the documentation library folder".into()),
    });
    cx.spawn(async move |cx| {
        let Some(path) = paths
            .await
            .context("choosing the documentation library")??
            .and_then(|paths| paths.into_iter().next())
        else {
            return anyhow::Ok(());
        };
        let library = path.to_string_lossy().into_owned();
        cx.update(|cx| {
            settings::update_settings_file(fs, cx, move |settings, _| {
                settings
                    .specweave
                    .get_or_insert_default()
                    .docs
                    .get_or_insert_default()
                    .library = Some(library);
            });
        });
        Ok(())
    })
    .detach_and_log_err(cx);
}

/// The PDFium instance of the process. PDFium allows one: dropping an instance shuts the
/// library down for every other, so it is created once and never dropped.
fn pdf_engine() -> std::result::Result<Arc<PdfEngine>, SharedString> {
    static ENGINE: OnceLock<std::result::Result<Arc<PdfEngine>, SharedString>> = OnceLock::new();
    ENGINE
        .get_or_init(|| {
            PdfEngine::load(&pdfium_directories())
                .map(Arc::new)
                .map_err(|error| SharedString::from(format!("{error:#}")))
        })
        .clone()
}

/// Where PDFium is looked for: next to the executable (Windows installer and `cargo run`),
/// in `lib/` of the Linux package, and in `target/pdfium` of a source checkout.
fn pdfium_directories() -> Vec<PathBuf> {
    let mut directories = Vec::new();
    if let Some(directory) = std::env::current_exe()
        .ok()
        .and_then(|executable| executable.parent().map(Path::to_path_buf))
    {
        directories.push(directory.join("..").join("lib"));
        directories.push(directory);
    }
    if option_env!("ZED_BUNDLE").is_none() {
        directories.push(PathBuf::from(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/pdfium"
        )));
    }
    directories
}

impl DocsStore {
    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalDocsStore>().0.clone()
    }

    /// The local models of `docs_extract`.
    pub fn models(&self) -> Arc<Mutex<LocalModels>> {
        self.models.clone()
    }

    /// The SQLite file of the documentation index.
    pub fn index_path(&self) -> &Path {
        &self.index_path
    }

    pub fn library_root(&self) -> Option<&Path> {
        self.library_root.as_deref()
    }

    pub fn state(&self) -> &IndexingState {
        &self.state
    }

    pub fn status(&self) -> &IndexStatus {
        &self.status
    }

    pub fn facets(&self) -> &Facets {
        &self.facets
    }

    pub fn last_report(&self) -> Option<&UpdateReport> {
        self.last_report.as_ref()
    }

    pub fn error(&self) -> Option<&SharedString> {
        self.error.as_ref()
    }

    pub fn mirror(&self) -> Option<&Mirror> {
        self.library.as_ref().and_then(|library| library.mirror())
    }

    /// Why PDFium is not available.
    pub fn engine_error(&self) -> Option<&SharedString> {
        self.engine.as_ref().err()
    }

    pub fn source_path(&self, key: &str) -> Option<PathBuf> {
        self.library.as_ref().and_then(|library| {
            library
                .sources()
                .iter()
                .find(|source| source.key == key)
                .map(|source| source.path.clone())
        })
    }

    /// Brings the index in line with the library, in the background.
    pub fn reindex(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
        self.error = None;
        let Some(root) = self.library_root.clone() else {
            self.state = IndexingState::Idle;
            self.indexing = None;
            cx.notify();
            return;
        };
        self.state = IndexingState::Loading;
        cx.notify();

        let index_path = self.index_path.clone();
        let engine = self.engine.clone().ok();
        let cancel = self.cancel.clone();
        let models = self.models.clone();
        let (ready_tx, ready_rx) = oneshot::channel();
        let (progress_tx, mut progress_rx) = mpsc::unbounded();
        // Indexing and embedding can take most of an hour: they run on a thread of their own
        // rather than holding one of the shared background threads for that long.
        let (done_tx, done_rx) = oneshot::channel();
        let run = move || {
            // The existing index stays searchable while the update runs.
            let reader = Index::open(&index_path)?;
            let library = Arc::new(Library::load(&root)?);
            ready_tx
                .send(Snapshot {
                    status: reader.status()?,
                    facets: reader.facets()?,
                    reader,
                    library: library.clone(),
                })
                .ok();
            let writer = Index::open(&index_path)?;
            let report = writer.update(
                &library,
                engine.as_deref(),
                &|| cancel.load(Ordering::Relaxed),
                &mut |progress| {
                    progress_tx
                        .unbounded_send(Progress::Documents(progress))
                        .ok();
                },
            )?;
            // Preparing the search by meaning cannot spoil the update, so its failure is only
            // reported.
            let embedding = if report.cancelled {
                Ok(())
            } else {
                embed_paragraphs(
                    &writer,
                    &models,
                    &|| cancel.load(Ordering::Relaxed),
                    &mut |progress| {
                        progress_tx.unbounded_send(Progress::Vectors(progress)).ok();
                    },
                )
            };
            anyhow::Ok((report, writer.status()?, writer.facets()?, embedding))
        };
        let spawned = std::thread::Builder::new()
            .name("docs-indexer".into())
            .spawn(move || {
                done_tx.send(run()).ok();
            });
        let work = async move {
            spawned.context("starting the indexing thread")?;
            done_rx
                .await
                .map_err(|_| anyhow!("the indexing thread stopped unexpectedly"))?
        };

        self.indexing = Some(cx.spawn(async move |this, cx| {
            let mut work = std::pin::pin!(work.fuse());
            let mut ready_rx = ready_rx.fuse();
            let outcome = loop {
                // The snapshot is sent before the work ends, so it is always applied first.
                futures::select_biased! {
                    snapshot = ready_rx => {
                        if let Ok(snapshot) = snapshot {
                            this.update(cx, |store, cx| {
                                store.reader = Some(Arc::new(Mutex::new(snapshot.reader)));
                                store.library = Some(snapshot.library);
                                store.status = snapshot.status;
                                store.facets = snapshot.facets;
                                cx.notify();
                            })
                            .ok();
                        }
                    }
                    progress = progress_rx.next() => {
                        if let Some(progress) = progress {
                            this.update(cx, |store, cx| {
                                store.state = match progress {
                                    Progress::Documents(progress) => IndexingState::Indexing(progress),
                                    Progress::Vectors(progress) => IndexingState::Embedding(progress),
                                };
                                cx.notify();
                            })
                            .ok();
                        }
                    }
                    outcome = work => break outcome,
                }
            };
            this.update(cx, |store, cx| {
                store.state = IndexingState::Idle;
                match outcome {
                    Ok((report, status, facets, embedding)) => {
                        store.status = status;
                        store.facets = facets;
                        store.last_report = Some(report);
                        if let Err(error) = embedding {
                            store.error = Some(
                                format!("Preparing the search by meaning failed: {error:#}").into(),
                            );
                        }
                    }
                    Err(error) => store.error = Some(format!("{error:#}").into()),
                }
                cx.notify();
            })
            .log_err();
        }));
    }

    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    pub fn search(&self, query: SearchQuery, cx: &App) -> Task<Result<Vec<SearchHit>>> {
        self.read_index(cx, move |index| index.search(&query))
    }

    pub fn document(&self, key: String, cx: &App) -> Task<Result<Option<IndexedDocument>>> {
        self.read_index(cx, move |index| index.document(&key))
    }

    pub fn page(&self, key: String, page: u32, cx: &App) -> Task<Result<Option<IndexedPage>>> {
        self.read_index(cx, move |index| index.page(&key, page))
    }

    pub fn translation_request(
        &self,
        key: String,
        page: u32,
        language: Language,
        cx: &App,
    ) -> Task<Result<String>> {
        self.read_index(cx, move |index| {
            tools::translation_request(index, &key, page, language)
        })
    }

    pub fn bookmarks(&self, key: String, cx: &App) -> Task<Result<Vec<Bookmark>>> {
        self.read_index(cx, move |index| index.bookmarks(&key))
    }

    /// Renders 1-based `page` of the PDF with catalog id `key`, `width` pixels wide.
    pub fn render(&self, key: &str, page: u32, width: u32, cx: &App) -> Task<Result<RenderedPage>> {
        let engine = match &self.engine {
            Ok(engine) => engine.clone(),
            Err(error) => return Task::ready(Err(anyhow!("{error}"))),
        };
        let Some(path) = self.source_path(key) else {
            return Task::ready(Err(anyhow!("{key} is not in the documentation library")));
        };
        cx.background_spawn(async move { engine.render(&path, page, width) })
    }

    /// Runs `read` on the index, in the background.
    pub fn read_index<T: Send + 'static>(
        &self,
        cx: &App,
        read: impl FnOnce(&Index) -> Result<T> + Send + 'static,
    ) -> Task<Result<T>> {
        let Some(reader) = self.reader.clone() else {
            return Task::ready(Err(anyhow!("the documentation index is not open yet")));
        };
        cx.background_spawn(async move {
            let index = reader
                .lock()
                .map_err(|_| anyhow!("the documentation index is unavailable"))?;
            read(&index)
        })
    }
}

/// Gives a vector to the paragraphs that have none, with the local embedding model; without the
/// models there is nothing to do, and `docs_extract` says why it does not search by meaning.
fn embed_paragraphs(
    index: &Index,
    models: &Mutex<LocalModels>,
    cancelled: &dyn Fn() -> bool,
    progress: &mut dyn FnMut(VectorProgress),
) -> Result<()> {
    let status = index.vector_progress(EMBEDDER.sha256)?;
    if status.done == status.total {
        return Ok(());
    }
    let lock = || {
        models
            .lock()
            .map_err(|_| anyhow!("the local models are unavailable"))
    };
    match lock()?.embedder() {
        Ok(_) => {}
        Err(reason) if reason == MODELS_MISSING => return Ok(()),
        Err(reason) => return Err(anyhow!(reason)),
    }
    // The lock is taken for each batch, so that agents can use the models in between.
    let mut embed = |texts: &[String]| -> Result<Vec<Vec<i8>>> {
        let mut models = lock()?;
        let embedder = models.embedder().map_err(|reason| anyhow!(reason))?;
        embedder
            .embed(texts)?
            .iter()
            .map(|embedding| quantize(embedding))
            .collect()
    };
    index.embed_paragraphs(EMBEDDER.sha256, &mut embed, cancelled, progress)?;
    Ok(())
}

/// The index and library as they are when an update starts.
struct Snapshot {
    reader: Index,
    library: Arc<Library>,
    status: IndexStatus,
    facets: Facets,
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::TestAppContext;
    use sha2::{Digest as _, Sha256};
    use specweave_docs::SourceKind;

    const MANUAL: &str = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../specweave_docs/tests/fixtures/manual.pdf"
    );

    #[gpui::test]
    async fn indexes_the_configured_library(cx: &mut TestAppContext) {
        let directory = tempfile::tempdir().expect("temporary directory");
        let library = directory.path().join("library");
        std::fs::create_dir_all(library.join("vendor")).expect("library folder");
        let manual = std::fs::read(MANUAL).expect("fixture");
        std::fs::write(library.join("vendor/manual.pdf"), &manual).expect("fixture copy");
        let sha256: String = Sha256::digest(&manual)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        let catalog = serde_json::json!({
            "schema": 1,
            "documents": [{
                "id": "test-manual", "title": "Test manual", "revision": "001",
                "path": "vendor/manual.pdf", "sha256": sha256, "vendor": "Intel",
            }],
        });
        std::fs::write(library.join("catalog.json"), catalog.to_string()).expect("catalog");

        let index_path = directory.path().join("index.db");
        let library_setting = library.to_string_lossy().into_owned();
        cx.update(|cx| {
            let mut settings = SettingsStore::test(cx);
            settings
                .set_user_settings(
                    &serde_json::json!({ "specweave": { "docs": { "library": library_setting } } })
                        .to_string(),
                    cx,
                )
                .expect("user settings");
            cx.set_global(settings);
            init_with_index(index_path, cx);
        });

        // Indexing runs on a thread of its own, which wakes the test from outside: wait for it to
        // report back.
        cx.executor().allow_parking();
        let store = cx.update(|cx| DocsStore::global(cx));
        for _ in 0..500 {
            cx.run_until_parked();
            let done = store.read_with(cx, |store, _| {
                store.state() == &IndexingState::Idle
                    && (store.status().documents > 0 || store.error().is_some())
            });
            if done {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        store.read_with(cx, |store, _| {
            assert_eq!(store.state(), &IndexingState::Idle);
            assert_eq!(store.error(), None);
            assert_eq!(store.engine_error(), None);
            assert_eq!(store.status().documents, 1);
            assert_eq!(store.facets().vendors, vec!["Intel"]);
        });

        let search = store.read_with(cx, |store, cx| {
            store.search(
                SearchQuery {
                    text: "encrypted".into(),
                    limit: 5,
                    ..Default::default()
                },
                cx,
            )
        });
        let hits = search.await.expect("search");
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].kind, SourceKind::Pdf);
        assert_eq!(hits[0].citation(), "`test-manual` rev. 001 §12.11.1 (p. 2)");

        let render = store.read_with(cx, |store, cx| store.render("test-manual", 1, 200, cx));
        let page = render.await.expect("render");
        assert_eq!(page.width, 200);
    }
}
