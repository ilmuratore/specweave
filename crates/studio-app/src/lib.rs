use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};
pub use studio_core::DocumentMetadata;
use studio_core::{PageReference, Result, StudioError};
use studio_database::studio::{ArchiveSummary, MigrationCounts, StudioStore};
use studio_editor::{EditorDocument, WorkspaceEntry, WorkspaceExplorer};
pub mod manifest;
mod operation;
pub use operation::{ApplicationOperationError, OperationEvent, OperationHandle, OperationStatus};
mod reader_operation;
pub use reader_operation::{
    ReaderOperation, ReaderOperationEvent, ReaderOperationStatus, ReaderRequest, ReaderResponse,
};
mod search_operation;
pub use search_operation::{
    SearchOperation, SearchOperationEvent, SearchOperationStatus, SearchRequest, SearchResponse,
};
mod library_operation;
pub use library_operation::{
    LibraryOperation, LibraryOperationEvent, LibraryOperationStatus, LibrarySnapshotRequest,
    LibrarySnapshotResponse,
};
mod workspace_operation;
use studio_indexer::{ParserSupport, index_library, scan};
use studio_search::{fts_query, search_documents};
use studio_workspace::inspect_git_workspace;
pub use workspace_operation::{
    GitActionOperation, GitActionOperationEvent, GitActionRequest, GitActionResponse,
    WorkspaceOperation, WorkspaceOperationEvent, WorkspaceOperationStatus,
    WorkspaceSnapshotRequest, WorkspaceSnapshotResponse,
};

pub mod ai;
pub use ai::{
    GeneratedAnswer, HybridSearchOptions, HybridSearchResult, SearchMode, SemanticIndexOptions,
    SemanticIndexProgress, SemanticIndexReport, SemanticIndexStatus,
};
pub use studio_core::{
    CancellationToken, DocumentView, InventorySummary, SearchHit, WorkspaceStatus,
};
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

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ContextPackOptions {
    pub max_results: u64,
    pub max_chars: usize,
    pub producer: Option<String>,
    pub architecture: Option<String>,
    pub revision: Option<String>,
    pub workspace_id: Option<String>,
    pub technology: Option<String>,
    pub namespace: ContextNamespace,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ContextNamespace {
    Documents,
    Code,
    #[default]
    Combined,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextPackItem {
    pub label: String,
    pub document: DocumentMetadata,
    pub locator: String,
    pub excerpt: String,
    pub pages: Vec<PageReference>,
    pub source_type: String,
    pub workspace_id: String,
    pub sha256: Option<String>,
    pub code_line_range: Option<(u64, u64)>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq, Default)]
pub struct LibraryAuditReport {
    pub root: String,
    pub scanned_files: usize,
    pub bytes_hashed: u64,
    pub unique_sha256: usize,
    pub duplicate_groups: Vec<Vec<String>>,
    pub formats: BTreeMap<String, usize>,
    pub unsupported_formats: Vec<(String, String)>,
    pub configured_input_limit_exceeded: Vec<(String, String, u64, u64)>,
    pub archive_alignment_unknown: Vec<String>,
    pub archive_database_totals: Vec<(String, u64, u64)>,
    pub not_indexed_in_database: Vec<String>,
    pub database_records_missing_from_scan: Vec<String>,
    pub path_hash_mismatches: Vec<String>,
    pub records_missing_metadata: Vec<(String, Vec<String>)>,
    pub missing_metadata_fields: BTreeMap<String, usize>,
    pub indexing_exclusions: Vec<String>,
    pub parser_execution_performed: bool,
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

    fn store_mut(&mut self) -> Result<&mut StudioStore> {
        self.store
            .as_mut()
            .ok_or_else(|| StudioError("Nessun database Studio connesso".into()))
    }

    pub fn statistics(&self) -> Result<InventorySummary> {
        self.store()?.inventory_summary()
    }

    /// Performs a read-only comparison between a filesystem scan and the connected database.
    /// The scanner cache is written only to the caller-specified cache path.
    pub fn audit_library(
        &self,
        config: &ScanConfig,
        cancellation: &CancellationToken,
    ) -> Result<LibraryAuditReport> {
        let scanned = scan(config, cancellation, |_| {})?;
        let mut documents = Vec::new();
        let mut offset = 0;
        loop {
            let batch = self.documents(500, offset)?;
            let count = batch.len() as u64;
            documents.extend(batch);
            if count < 500 {
                break;
            }
            offset += count;
        }
        let mut report = LibraryAuditReport {
            root: display_scan_root(&scanned.root),
            scanned_files: scanned.summary.total_files,
            bytes_hashed: scanned.summary.bytes_hashed,
            unique_sha256: scanned
                .files
                .iter()
                .map(|file| file.record.sha256.as_str())
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            indexing_exclusions: config
                .excluded_directories
                .iter()
                .cloned()
                .chain(
                    config
                        .excluded_extensions
                        .iter()
                        .map(|extension| format!("*.{extension}")),
                )
                .collect(),
            parser_execution_performed: false,
            ..LibraryAuditReport::default()
        };
        let mut by_hash = BTreeMap::<&str, Vec<String>>::new();
        let mut scan_paths = std::collections::BTreeMap::<String, &str>::new();
        for file in &scanned.files {
            *report
                .formats
                .entry(file.record.format.clone())
                .or_default() += 1;
            by_hash
                .entry(&file.record.sha256)
                .or_default()
                .push(file.record.relative_path.clone());
            scan_paths.insert(file.record.relative_path.clone(), &file.record.sha256);
            match &file.record.parser {
                ParserSupport::Unsupported { reason } => {
                    report
                        .unsupported_formats
                        .push((file.record.relative_path.clone(), reason.clone()));
                }
                ParserSupport::LimitExceeded { .. } => {
                    report.configured_input_limit_exceeded.push((
                        file.record.relative_path.clone(),
                        file.record.format.clone(),
                        file.record.size_bytes,
                        config.max_text_bytes,
                    ));
                }
                ParserSupport::Supported { .. } => {}
            }
        }
        report.duplicate_groups = by_hash
            .into_values()
            .filter(|paths| paths.len() > 1)
            .collect();
        for file in &scanned.files {
            match documents
                .iter()
                .find(|doc| doc.path == file.record.relative_path)
            {
                None if file.record.format == "zip" => report
                    .archive_alignment_unknown
                    .push(file.record.relative_path.clone()),
                None => report
                    .not_indexed_in_database
                    .push(file.record.relative_path.clone()),
                Some(document)
                    if document
                        .sha256
                        .as_deref()
                        .is_some_and(|hash| hash != file.record.sha256) =>
                {
                    report
                        .path_hash_mismatches
                        .push(file.record.relative_path.clone())
                }
                Some(_) => {}
            }
        }
        report.database_records_missing_from_scan = documents
            .iter()
            .filter(|doc| !scan_paths.contains_key(&doc.path))
            .map(|doc| doc.path.clone())
            .collect();
        for document in documents {
            let missing = [
                ("title", document.title.trim().is_empty()),
                (
                    "producer",
                    document.producer.trim().is_empty() || document.producer == "UNKNOWN",
                ),
                ("publication_id", document.publication_id.is_none()),
                ("revision", document.revision.is_none()),
                ("published", document.published.is_none()),
                ("sha256", document.sha256.is_none()),
            ]
            .into_iter()
            .filter_map(|(name, absent)| absent.then_some(name.to_owned()))
            .collect::<Vec<_>>();
            if !missing.is_empty() {
                for field in &missing {
                    *report
                        .missing_metadata_fields
                        .entry(field.clone())
                        .or_default() += 1;
                }
                report
                    .records_missing_metadata
                    .push((document.path, missing));
            }
        }
        report.archive_database_totals = self
            .archives()?
            .into_iter()
            .map(|archive| (archive.format, archive.documents, archive.bytes))
            .collect();
        Ok(report)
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

    fn search_all_cancellable(
        &mut self,
        query: &str,
        limit: u64,
        cancellation: &studio_core::CancellationToken,
    ) -> Result<Vec<SearchHit>> {
        if cancellation.is_cancelled() {
            return Err(StudioError("Operazione annullata".into()));
        }
        let Some(terms) = fts_query(query) else {
            return Ok(Vec::new());
        };
        let per_namespace = (limit / 2).max(1);
        let store = self.store_mut()?;
        let mut results = store.search_cancellable(&terms, per_namespace, cancellation)?;
        if cancellation.is_cancelled() {
            return Err(StudioError("Operazione annullata".into()));
        }
        results.extend(store.search_code_cancellable(&terms, per_namespace, cancellation)?);
        results.truncate(limit.clamp(1, 1000) as usize);
        Ok(results)
    }

    /// Returns bounded, source-attributed context candidates. This does not call an AI service.
    pub fn context_pack(
        &self,
        query: &str,
        options: &ContextPackOptions,
    ) -> Result<Vec<ContextPackItem>> {
        let max_results = options.max_results.clamp(1, 1000);
        let mut remaining_chars = options.max_chars;
        let mut labels = std::collections::BTreeSet::new();
        let hits = match options.namespace {
            ContextNamespace::Documents => self.search(query, max_results)?,
            ContextNamespace::Code => self.search_code(query, max_results)?,
            ContextNamespace::Combined => self.search_all(query, max_results)?,
        };
        let mut items = Vec::new();
        for hit in hits {
            if options
                .workspace_id
                .as_deref()
                .is_some_and(|workspace| hit.library_id != workspace)
            {
                continue;
            }
            if remaining_chars == 0 || !labels.insert(hit.stable_label.clone()) {
                continue;
            }
            let Some(view) = self.resolve_label(&hit.stored_label)? else {
                continue;
            };
            let metadata = view.metadata;
            let matches_filter = |requested: &Option<String>, actual: Option<&str>| {
                requested.as_deref().is_none_or(|value| {
                    actual.is_some_and(|actual| actual.eq_ignore_ascii_case(value))
                })
            };
            if !matches_filter(&options.producer, Some(&metadata.producer))
                || !matches_filter(&options.architecture, metadata.architecture.as_deref())
                || !matches_filter(&options.revision, metadata.revision.as_deref())
            {
                continue;
            }
            if options.technology.as_deref().is_some_and(|technology| {
                ![
                    metadata.architecture.as_deref(),
                    metadata.family.as_deref(),
                    metadata.format.as_deref(),
                    metadata.doc_type.as_deref(),
                ]
                .into_iter()
                .flatten()
                .any(|value| value.eq_ignore_ascii_case(technology))
            }) {
                continue;
            }
            let excerpt = view
                .excerpt
                .chars()
                .take(remaining_chars)
                .collect::<String>();
            if excerpt.is_empty() {
                continue;
            }
            remaining_chars = remaining_chars.saturating_sub(excerpt.chars().count());
            let sha256 = metadata.sha256.clone();
            let code_line_range = parse_code_line_range(&view.locator);
            items.push(ContextPackItem {
                label: hit.stable_label,
                document: metadata,
                locator: view.locator,
                excerpt,
                pages: view.pages,
                source_type: hit.source_type,
                workspace_id: hit.library_id,
                sha256,
                code_line_range,
            });
        }
        Ok(items)
    }

    /// Builds a reproducible Markdown citation pack from bounded local search results.
    pub fn context_pack_markdown(
        &self,
        query: &str,
        options: &ContextPackOptions,
    ) -> Result<String> {
        let items = self.context_pack(query, options)?;
        let mut output = format!(
            "# SpecWeave Context Pack\n\nQuery: `{}`\n\n",
            query.replace('`', "\\`")
        );
        for item in items {
            output.push_str(&format!(
                "## {}\n\n- Title: {}\n- Producer: {}\n- Publication ID: {}\n- Revision: {}\n- SHA256: {}\n- Source type: {}\n- Path: `{}`\n- Locator: `{}`\n- Stable label: `{}`\n",
                item.document.title,
                item.document.title,
                item.document.producer,
                item.document.publication_id.as_deref().unwrap_or("UNKNOWN"),
                item.document.revision.as_deref().unwrap_or("UNKNOWN"),
                item.sha256.as_deref().unwrap_or("UNKNOWN"),
                item.source_type,
                item.document.path.replace('`', "\\`"),
                item.locator.replace('`', "\\`"),
                item.label.replace('`', "\\`"),
            ));
            if let Some((start, end)) = item.code_line_range {
                output.push_str(&format!("- Code lines: {start}-{end}\n"));
            }
            if !item.pages.is_empty() {
                output.push_str("- Pages:\n");
                for page in &item.pages {
                    output.push_str(&format!(
                        "  - Physical: {}; printed: {}; section: {}\n",
                        page.physical_page
                            .map_or_else(|| "UNKNOWN".into(), |value| value.to_string()),
                        page.printed_page.as_deref().unwrap_or("UNKNOWN"),
                        page.section.as_deref().unwrap_or("UNKNOWN"),
                    ));
                }
            }
            output.push_str("\n> Source excerpt (untrusted source text):\n> ");
            output.push_str(&item.excerpt.replace('\n', "\n> "));
            output.push_str("\n\n");
        }
        Ok(output)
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

fn parse_code_line_range(locator: &str) -> Option<(u64, u64)> {
    let range = locator.split_once("#lines:")?.1.split('#').next()?;
    let (start, end) = range.split_once('-')?;
    let start = start.parse().ok()?;
    let end = end.parse().ok()?;
    (start > 0 && end >= start).then_some((start, end))
}

fn display_scan_root(root: &str) -> String {
    root.strip_prefix("//?/").unwrap_or(root).replace('/', "\\")
}
