use std::path::{Path, PathBuf};
use studio_core::{DocumentMetadata, DocumentView, Result, StudioError};
use studio_database::studio::{ArchiveSummary, MigrationCounts, StudioStore};
use studio_indexer::index_library;
use studio_search::search_documents;
use studio_workspace::inspect_git_workspace;

pub use studio_core::{CancellationToken, InventorySummary, SearchHit, WorkspaceStatus};
pub use studio_database::studio::{ArchiveSummary as ArchiveInfo, DocumentRevision};
pub use studio_indexer::{
    DEFAULT_MAX_TEXT_BYTES, DocumentFailure, IndexOperationReport, IndexPhase, IndexProgress,
    ScanConfig, ScanReport,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplicationVerification {
    pub schema_version: u64,
    pub integrity_check: String,
    pub foreign_key_violations: u64,
    pub counts: MigrationCounts,
}

/// Application-facing session used by both the command line and desktop clients.
/// It owns the sole database service handle and supports an explicit disconnected state.
#[derive(Default)]
pub struct StudioApplication {
    store: Option<StudioStore>,
    database_path: Option<PathBuf>,
}

impl StudioApplication {
    pub fn connect(path: impl Into<PathBuf>) -> Result<Self> {
        let mut application = Self::default();
        application.reconnect(path)?;
        Ok(application)
    }

    /// Drops the prior connection first. A failed replacement leaves the session disconnected.
    pub fn reconnect(&mut self, path: impl Into<PathBuf>) -> Result<()> {
        self.store = None;
        self.database_path = None;
        let path = path.into();
        let store = StudioStore::open_read_only(&path)?;
        store.inventory_summary()?;
        self.database_path = Some(path);
        self.store = Some(store);
        Ok(())
    }

    pub fn initialize(path: impl AsRef<Path>) -> Result<Self> {
        StudioStore::create_empty(path.as_ref())?;
        Self::connect(path.as_ref().to_path_buf())
    }

    pub fn database_path(&self) -> Result<&Path> {
        self.database_path
            .as_deref()
            .ok_or_else(|| StudioError("Nessun database Studio connesso".into()))
    }

    fn store(&self) -> Result<&StudioStore> {
        self.store
            .as_ref()
            .ok_or_else(|| StudioError("Nessun database Studio connesso".into()))
    }

    pub fn statistics(&self) -> Result<InventorySummary> {
        self.store()?.inventory_summary()
    }

    pub fn documents(&self, limit: u64, offset: u64) -> Result<Vec<DocumentMetadata>> {
        self.store()?.list_documents(limit, offset)
    }

    pub fn document(&self, reference: &str) -> Result<Option<DocumentMetadata>> {
        self.store()?.document(reference)
    }

    pub fn search(&self, query: &str, limit: u64) -> Result<Vec<SearchHit>> {
        search_documents(self.store()?, query, limit)
    }

    pub fn resolve_label(&self, label: &str) -> Result<Option<DocumentView>> {
        self.store()?.show_label(label)
    }

    pub fn revisions(&self, document_id: &str) -> Result<Vec<DocumentRevision>> {
        self.store()?.revisions(document_id)
    }

    pub fn archives(&self) -> Result<Vec<ArchiveSummary>> {
        self.store()?.archives()
    }

    pub fn workspace_status(&self, path: impl AsRef<Path>) -> Result<WorkspaceStatus> {
        inspect_git_workspace(path)
    }

    pub fn resolve_source_path(
        &self,
        document_id: &str,
        library_root: &Path,
    ) -> Result<Option<PathBuf>> {
        self.store()?.resolve_source_path(document_id, library_root)
    }

    pub fn verify(&self) -> Result<ApplicationVerification> {
        Ok(ApplicationVerification {
            schema_version: self.store()?.schema_version()?,
            integrity_check: self.store()?.integrity_check()?,
            foreign_key_violations: self.store()?.foreign_key_violations()?,
            counts: self.store()?.counts()?,
        })
    }

    pub fn index_library(
        &self,
        config: &ScanConfig,
        library_id: &str,
        cancellation: &CancellationToken,
        progress: impl FnMut(IndexProgress),
    ) -> Result<IndexOperationReport> {
        let path = self.database_path()?.to_path_buf();
        let store = StudioStore::open_read_write(path)?;
        index_library(&store, config, library_id, cancellation, progress)
    }

    pub fn migrate_legacy(
        legacy_path: impl AsRef<Path>,
        destination: impl AsRef<Path>,
    ) -> Result<MigrationCounts> {
        StudioStore::migrate_legacy(legacy_path, destination)
    }

    pub fn backup(&self, destination: impl AsRef<Path>) -> Result<()> {
        self.store()?.backup_to(destination)
    }

    pub fn restore(backup: impl AsRef<Path>, destination: impl AsRef<Path>) -> Result<()> {
        StudioStore::restore_to(backup, destination)
    }
}
