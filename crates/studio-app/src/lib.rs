use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use studio_core::{DocumentMetadata, DocumentView, Result, StudioError};
use studio_database::studio::{ArchiveSummary, MigrationCounts, StudioStore};
use studio_editor::{EditorDocument, WorkspaceEntry, WorkspaceExplorer};
pub mod sources;
pub use sources::{
    OfficialSource, OfficialSourceRegistry, SourceError, SourceScope, SourceStatus, StagedCandidate,
};
use studio_indexer::index_library;
use studio_search::{fts_query, search_documents};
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
    pub fn open_git_repository(
        root: impl AsRef<Path>,
    ) -> std::result::Result<studio_workspace::GitRepository, studio_core::StudioError> {
        studio_workspace::GitRepository::open(root)
    }
    pub fn official_sources(
        path: impl Into<PathBuf>,
    ) -> std::result::Result<Vec<OfficialSource>, SourceError> {
        Ok(OfficialSourceRegistry::open(path)?.records().to_vec())
    }

    pub fn register_official_source(
        path: impl Into<PathBuf>,
        source: OfficialSource,
    ) -> std::result::Result<(), SourceError> {
        OfficialSourceRegistry::open(path)?.register(source)
    }

    pub fn check_official_source(
        path: impl Into<PathBuf>,
        id: &str,
    ) -> std::result::Result<(), SourceError> {
        OfficialSourceRegistry::open(path)?.check_network(id)
    }

    pub fn stage_official_candidate(
        path: impl Into<PathBuf>,
        id: &str,
        candidate: &Path,
        staging_root: &Path,
        max_bytes: u64,
    ) -> std::result::Result<StagedCandidate, SourceError> {
        OfficialSourceRegistry::open(path)?.stage_local_candidate(
            id,
            candidate,
            staging_root,
            max_bytes,
        )
    }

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

    pub fn first_document_reference(&self, document_id: &str) -> Result<Option<SearchHit>> {
        self.store()?.first_document_reference(document_id)
    }

    pub fn search(&self, query: &str, limit: u64) -> Result<Vec<SearchHit>> {
        search_documents(self.store()?, query, limit)
    }

    pub fn search_code(&self, query: &str, limit: u64) -> Result<Vec<SearchHit>> {
        let Some(terms) = fts_query(query) else {
            return Ok(Vec::new());
        };
        self.store()?.search_code(&terms, limit)
    }

    pub fn search_all(&self, query: &str, limit: u64) -> Result<Vec<SearchHit>> {
        let per_namespace = (limit / 2).max(1);
        let mut results = self.search(query, per_namespace)?;
        results.extend(self.search_code(query, per_namespace)?);
        results.truncate(limit.clamp(1, 1000) as usize);
        Ok(results)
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

    pub fn workspace_identity(path: impl AsRef<Path>) -> Result<String> {
        let canonical =
            std::fs::canonicalize(path).map_err(|error| StudioError(error.to_string()))?;
        let normalized = canonical
            .to_string_lossy()
            .to_ascii_lowercase()
            .replace('\\', "/");
        let hash = Sha256::digest(normalized.as_bytes())
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        Ok(format!("workspace-{}", &hash[..24]))
    }

    pub fn explore_workspace(
        &self,
        root: impl AsRef<Path>,
        relative_directory: &Path,
        excluded_names: impl IntoIterator<Item = String>,
        excluded_extensions: impl IntoIterator<Item = String>,
    ) -> std::result::Result<Vec<WorkspaceEntry>, studio_editor::EditorError> {
        WorkspaceExplorer::new(root, excluded_names)?
            .with_excluded_extensions(excluded_extensions)
            .list(relative_directory)
    }

    pub fn open_workspace_file(
        &self,
        root: impl AsRef<Path>,
        relative_path: &Path,
        excluded_names: impl IntoIterator<Item = String>,
        excluded_extensions: impl IntoIterator<Item = String>,
        max_bytes: u64,
    ) -> std::result::Result<EditorDocument, studio_editor::EditorError> {
        WorkspaceExplorer::new(root, excluded_names)?
            .with_excluded_extensions(excluded_extensions)
            .open_file(relative_path, max_bytes)
    }

    pub fn index_workspace(
        &self,
        workspace_id: &str,
        config: &ScanConfig,
        cancellation: &CancellationToken,
        progress: impl FnMut(IndexProgress),
    ) -> Result<IndexOperationReport> {
        self.index_library(config, workspace_id, cancellation, progress)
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
