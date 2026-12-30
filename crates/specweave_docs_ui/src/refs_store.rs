//! The code reference libraries shared by every window: each configured folder has its own
//! index, updated in the background, and the agents read all of them together.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use anyhow::{Context as _, Result, anyhow};
use fs::Fs;
use futures::{
    FutureExt as _, StreamExt as _,
    channel::{mpsc, oneshot},
};
use gpui::{App, AppContext as _, Context, Entity, Global, PathPromptOptions, Task, TaskExt as _};
use settings::{Settings as _, SettingsStore};
use sha2::{Digest as _, Sha256};
use specweave_docs::refs::{
    CodeHit, CodeIndex, CodeIndexStatus, CodeLibrary, CodeQuery, CodeUpdateProgress, LicenseClass,
    SOURCES_DIR,
};
use util::ResultExt as _;

use crate::DocsSettings;

/// The folder, next to the documentation index, with one index per code library.
const REFS_DIR: &str = "refs";

/// The code libraries, their indexes and the state of their update.
pub struct RefsStore {
    /// The folders of the settings, then those of the plugins, each once.
    roots: Vec<PathBuf>,
    settings_roots: Vec<PathBuf>,
    /// The code libraries that the plugins of the open projects bring.
    plugin_roots: Vec<PathBuf>,
    index_dir: PathBuf,
    libraries: Vec<RefsLibrary>,
    /// The index of each searchable library, by the name in its catalog.
    readers: Vec<(String, Arc<Mutex<CodeIndex>>)>,
    state: RefsState,
    cancel: Arc<AtomicBool>,
    indexing: Option<Task<()>>,
}

/// One configured code library, as the last update left it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefsLibrary {
    pub root: PathBuf,
    /// The name in its catalog, once the catalog has been read.
    pub name: Option<String>,
    pub status: CodeIndexStatus,
    /// Why the library is not searchable, if it is not.
    pub error: Option<String>,
}

/// A piece of code found for the documentation panel, with the file of its copy.
#[derive(Clone, Debug, PartialEq)]
pub struct RefsHit {
    pub hit: CodeHit,
    pub file: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RefsState {
    Idle,
    Indexing {
        library: String,
        progress: CodeUpdateProgress,
    },
}

struct GlobalRefsStore(Entity<RefsStore>);

impl Global for GlobalRefsStore {}

/// The index of the code library at `root`: its name comes from the folder, so that it is
/// known from the settings alone, before the catalog is read.
pub fn code_index_file(index_dir: &Path, root: &Path) -> PathBuf {
    let digest = Sha256::digest(root.to_string_lossy().as_bytes());
    let name: String = digest[..8]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    index_dir.join(REFS_DIR).join(format!("{name}.db"))
}

pub(crate) fn init(index_dir: PathBuf, cx: &mut App) {
    let store = cx.new(|cx| {
        let settings_roots = DocsSettings::get_global(cx).code_libraries.clone();
        // The indexes of the last update serve the agents while the new one runs: an agent
        // whose session starts meanwhile still gets the libraries its role allows.
        let (libraries, readers) = open_existing(&settings_roots, &index_dir);
        let mut store = RefsStore {
            roots: settings_roots.clone(),
            settings_roots,
            plugin_roots: Vec::new(),
            index_dir,
            libraries,
            readers,
            state: RefsState::Idle,
            cancel: Arc::new(AtomicBool::new(false)),
            indexing: None,
        };
        cx.observe_global::<SettingsStore>(|store: &mut RefsStore, cx| {
            let roots = DocsSettings::get_global(cx).code_libraries.clone();
            if roots != store.settings_roots {
                store.settings_roots = roots;
                store.update_roots(cx);
            }
        })
        .detach();
        store.reindex(cx);
        store
    });
    cx.set_global(GlobalRefsStore(store));
}

/// Asks for the folder of a code library and adds it to the user settings.
pub(crate) fn add_code_library(fs: Arc<dyn Fs>, cx: &mut App) {
    let paths = cx.prompt_for_paths(PathPromptOptions {
        files: false,
        directories: true,
        multiple: false,
        prompt: Some("Choose the folder of a code library".into()),
    });
    cx.spawn(async move |cx| {
        let Some(path) = paths
            .await
            .context("choosing the code library")??
            .and_then(|paths| paths.into_iter().next())
        else {
            return anyhow::Ok(());
        };
        let library = path.to_string_lossy().into_owned();
        cx.update(|cx| {
            settings::update_settings_file(fs, cx, move |settings, _| {
                let libraries = settings
                    .specweave
                    .get_or_insert_default()
                    .docs
                    .get_or_insert_default()
                    .code_libraries
                    .get_or_insert_default();
                if !libraries.contains(&library) {
                    libraries.push(library);
                }
            });
        });
        Ok(())
    })
    .detach_and_log_err(cx);
}

impl RefsStore {
    pub fn global(cx: &App) -> Entity<Self> {
        cx.global::<GlobalRefsStore>().0.clone()
    }

    /// The store, if SpecWeave has started it.
    pub fn try_global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<GlobalRefsStore>()
            .map(|store| store.0.clone())
    }

    /// The configured folders, in the order of the settings.
    pub fn roots(&self) -> &[PathBuf] {
        &self.roots
    }

    /// The searchable libraries, by the name in their catalogs, with their index files, in the
    /// order of the settings: what an agent may be given, by its role. A library that is not
    /// searchable is left out, as its index could hold code from before it stopped being.
    pub fn searchable(&self) -> Vec<(String, PathBuf)> {
        self.libraries
            .iter()
            .filter(|library| library.error.is_none())
            .filter_map(|library| {
                let name = library.name.clone()?;
                Some((name, code_index_file(&self.index_dir, &library.root)))
            })
            .collect()
    }

    /// Adds the code libraries that a project's plugins bring. They stay until SpecWeave
    /// restarts, like the plugins' tasks.
    pub fn add_plugin_roots(&mut self, roots: Vec<PathBuf>, cx: &mut Context<Self>) {
        let mut changed = false;
        for root in roots {
            if !self.plugin_roots.contains(&root) {
                self.plugin_roots.push(root);
                changed = true;
            }
        }
        if changed {
            self.update_roots(cx);
        }
    }

    fn update_roots(&mut self, cx: &mut Context<Self>) {
        let mut roots = self.settings_roots.clone();
        for root in &self.plugin_roots {
            if !roots.contains(root) {
                roots.push(root.clone());
            }
        }
        if roots != self.roots {
            self.roots = roots;
            self.reindex(cx);
        }
    }

    /// The pieces of code that match `text` in the libraries named in `access`, each with the
    /// least strict class of code the reader may see in it, best first, for the documentation
    /// panel.
    pub fn search(
        &self,
        access: &[(String, LicenseClass)],
        text: String,
        limit: usize,
        cx: &App,
    ) -> Task<Result<Vec<RefsHit>>> {
        let searched: Vec<(Arc<Mutex<CodeIndex>>, LicenseClass, PathBuf)> = self
            .readers
            .iter()
            .filter_map(|(name, reader)| {
                let (_, class) = access.iter().find(|(allowed, _)| allowed == name)?;
                let root = self
                    .libraries
                    .iter()
                    .find(|library| library.name.as_deref() == Some(name.as_str()))?
                    .root
                    .clone();
                Some((reader.clone(), *class, root))
            })
            .collect();
        cx.background_spawn(async move {
            // As `refs_search`: all the words first, then any of them.
            for any_word in [false, true] {
                let mut hits = Vec::new();
                for (reader, max_class, root) in &searched {
                    let index = reader
                        .lock()
                        .map_err(|_| anyhow!("a code index is unavailable"))?;
                    let found = index.search(&CodeQuery {
                        text: text.clone(),
                        entry: None,
                        max_class: *max_class,
                        limit,
                        any_word,
                    })?;
                    hits.extend(found.into_iter().map(|hit| RefsHit {
                        file: root.join(SOURCES_DIR).join(&hit.entry).join(&hit.path),
                        hit,
                    }));
                }
                if !hits.is_empty() {
                    hits.sort_by(|a, b| {
                        b.hit
                            .exact
                            .cmp(&a.hit.exact)
                            .then(a.hit.rank.total_cmp(&b.hit.rank))
                    });
                    hits.truncate(limit);
                    return Ok(hits);
                }
            }
            Ok(Vec::new())
        })
    }

    pub fn libraries(&self) -> &[RefsLibrary] {
        &self.libraries
    }

    pub fn state(&self) -> &RefsState {
        &self.state
    }

    pub fn cancel(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Brings the index of every configured library in line with it, in the background. Entry
    /// ids must be unique across the libraries, since citations name entries by id: a library
    /// that repeats an id of an earlier one is not searchable.
    pub fn reindex(&mut self, cx: &mut Context<Self>) {
        self.cancel.store(true, Ordering::Relaxed);
        self.cancel = Arc::new(AtomicBool::new(false));
        let roots = self.roots.clone();
        let index_dir = self.index_dir.clone();
        let cancel = self.cancel.clone();
        let (progress_tx, mut progress_rx) = mpsc::unbounded();
        let (done_tx, done_rx) = oneshot::channel();
        let run = move || {
            let mut libraries = Vec::new();
            let mut readers = Vec::new();
            let mut ids: HashMap<String, String> = HashMap::new();
            for root in roots {
                let mut library = RefsLibrary {
                    root: root.clone(),
                    ..Default::default()
                };
                let index_path = code_index_file(&index_dir, &root);
                match index_library(&root, &index_path, &mut ids, &cancel, &progress_tx) {
                    Ok((name, status, reader)) => {
                        readers.push((name.clone(), Arc::new(Mutex::new(reader))));
                        library.name = Some(name);
                        library.status = status;
                    }
                    Err(error) => {
                        library.error = Some(format!("{error:#}"));
                        // An index left from before would serve code that is no longer valid;
                        // the next update that succeeds builds it again.
                        if index_path.exists() {
                            std::fs::remove_file(&index_path)
                                .with_context(|| {
                                    format!("removing the code index {}", index_path.display())
                                })
                                .log_err();
                        }
                    }
                }
                libraries.push(library);
            }
            (libraries, readers)
        };
        let spawned = std::thread::Builder::new()
            .name("refs-indexer".into())
            .spawn(move || {
                done_tx.send(run()).ok();
            });
        if spawned.log_err().is_none() {
            return;
        }

        self.indexing = Some(cx.spawn(async move |this, cx| {
            let mut done_rx = done_rx.fuse();
            let outcome = loop {
                futures::select_biased! {
                    outcome = done_rx => break outcome.ok(),
                    progress = progress_rx.next() => {
                        if let Some((library, progress)) = progress {
                            this.update(cx, |store, cx| {
                                store.state = RefsState::Indexing { library, progress };
                                cx.notify();
                            })
                            .ok();
                        }
                    }
                }
            };
            this.update(cx, |store, cx| {
                store.state = RefsState::Idle;
                if let Some((libraries, readers)) = outcome {
                    store.libraries = libraries;
                    store.readers = readers;
                }
                cx.notify();
            })
            .log_err();
        }));
    }

    /// Runs `read`, in the background, on the indexes of the libraries named in `access`, each
    /// with the least strict class of code the reader may see in it. A library the reader may not
    /// use is not given to `read` at all.
    pub fn read_indexes<T: Send + 'static>(
        &self,
        access: &[(String, LicenseClass)],
        cx: &App,
        read: impl FnOnce(&[(&CodeIndex, LicenseClass)]) -> Result<T> + Send + 'static,
    ) -> Task<Result<T>> {
        if self.roots.is_empty() {
            return Task::ready(Err(anyhow!(
                "no code library is configured (specweave.docs.code_libraries)"
            )));
        }
        let readers: Vec<(Arc<Mutex<CodeIndex>>, LicenseClass)> = self
            .readers
            .iter()
            .filter_map(|(name, reader)| {
                access
                    .iter()
                    .find(|(allowed, _)| allowed == name)
                    .map(|(_, class)| (reader.clone(), *class))
            })
            .collect();
        if readers.is_empty() {
            return Task::ready(Err(anyhow!(
                "no code library is open to you in this project"
            )));
        }
        cx.background_spawn(async move {
            let guards = readers
                .iter()
                .map(|(reader, class)| {
                    reader
                        .lock()
                        .map(|guard| (guard, *class))
                        .map_err(|_| anyhow!("a code index is unavailable"))
                })
                .collect::<Result<Vec<_>>>()?;
            let indexes: Vec<(&CodeIndex, LicenseClass)> = guards
                .iter()
                .map(|(guard, class)| (&**guard, *class))
                .collect();
            read(&indexes)
        })
    }
}

/// The libraries of `roots` that already have an index, opened for reading as the last update
/// left them; a library without one, or whose catalog cannot be read, waits for the update.
fn open_existing(
    roots: &[PathBuf],
    index_dir: &Path,
) -> (Vec<RefsLibrary>, Vec<(String, Arc<Mutex<CodeIndex>>)>) {
    let mut libraries = Vec::new();
    let mut readers = Vec::new();
    let mut ids: HashMap<String, String> = HashMap::new();
    for root in roots {
        let index_path = code_index_file(index_dir, root);
        if !index_path.is_file() {
            continue;
        }
        let opened = (|| -> Result<(String, CodeIndexStatus, CodeIndex)> {
            let library = CodeLibrary::load(root)?;
            let name = library.name().to_string();
            if let Some(entry) = library
                .entries()
                .iter()
                .find(|entry| ids.contains_key(&entry.id))
            {
                return Err(anyhow!("entry `{}` is in two code libraries", entry.id));
            }
            for entry in library.entries() {
                ids.insert(entry.id.clone(), name.clone());
            }
            let index = CodeIndex::open(&index_path)?;
            Ok((name, index.status()?, index))
        })();
        // A library that cannot be opened now is left to the update, which reports why.
        if let Ok((name, status, index)) = opened {
            readers.push((name.clone(), Arc::new(Mutex::new(index))));
            libraries.push(RefsLibrary {
                root: root.clone(),
                name: Some(name),
                status,
                error: None,
            });
        }
    }
    (libraries, readers)
}

/// Reads the catalog at `root`, updates its index at `index_path` and opens it for reading.
fn index_library(
    root: &Path,
    index_path: &Path,
    ids: &mut HashMap<String, String>,
    cancel: &AtomicBool,
    progress: &mpsc::UnboundedSender<(String, CodeUpdateProgress)>,
) -> Result<(String, CodeIndexStatus, CodeIndex)> {
    let library = CodeLibrary::load(root)?;
    let name = library.name().to_string();
    for entry in library.entries() {
        if let Some(other) = ids.get(&entry.id) {
            return Err(anyhow!(
                "entry `{}` is also in the code library `{other}`: ids must be unique across the libraries",
                entry.id
            ));
        }
    }
    for entry in library.entries() {
        ids.insert(entry.id.clone(), name.clone());
    }
    let writer = CodeIndex::open(index_path)?;
    writer.update(
        &library,
        &|| cancel.load(Ordering::Relaxed),
        &mut |update| {
            progress.unbounded_send((name.clone(), update)).ok();
        },
    )?;
    let status = writer.status()?;
    Ok((name, status, CodeIndex::open(index_path)?))
}

#[cfg(test)]
mod tests;
