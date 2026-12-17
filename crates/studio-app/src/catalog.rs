//! Configurable official-catalog discovery and local coverage comparison.
//!
//! Catalog pages are treated as discovery evidence only. Anchor text and a successful HTTPS
//! response do not prove document authenticity, publication status, revision currency, or license.

use crate::sources::acquisition::fetch_catalog_page;
use crate::sources::{read_persisted_json, registry_error, write_persisted_json};
use crate::{
    AcquisitionPolicy, CancellationToken, DocumentMetadata, MetadataProvenance, SourceError,
};
use scraper::{Html, Selector};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use std::{
    any::Any,
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::mpsc::{self, Receiver, TryRecvError},
    thread::{self, JoinHandle},
    time::{SystemTime, UNIX_EPOCH},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CatalogDiscoveryPhase {
    LoadingLocalIndex,
    FetchingCatalog,
    RecordingCandidates,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CatalogDiscoveryEvent {
    Progress(CatalogDiscoveryPhase),
    Completed(Result<CatalogDiscoveryReport, String>),
}

/// Owns the discovery worker; dropping the handle requests cancellation and joins it.
pub struct CatalogDiscoveryTask {
    receiver: Receiver<CatalogDiscoveryEvent>,
    cancellation: CancellationToken,
    worker: Option<JoinHandle<()>>,
}

impl CatalogDiscoveryTask {
    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    pub fn try_recv(&self) -> Result<CatalogDiscoveryEvent, TryRecvError> {
        self.receiver.try_recv()
    }

    pub fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancellation.is_cancelled()
    }

    pub(crate) fn start(
        operation: impl FnOnce(
            CancellationToken,
            &mpsc::Sender<CatalogDiscoveryEvent>,
        ) -> Result<CatalogDiscoveryReport, String>
        + Send
        + 'static,
    ) -> Self {
        let cancellation = CancellationToken::default();
        let worker_cancellation = cancellation.clone();
        let (sender, receiver) = mpsc::channel();
        let completion_sender = sender.clone();
        let worker = thread::Builder::new()
            .name("specweave-catalog-discovery".into())
            .spawn(move || {
                let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    operation(worker_cancellation, &sender)
                }))
                .unwrap_or_else(|panic| Err(format_worker_panic(panic)));
                let _ = sender.send(CatalogDiscoveryEvent::Completed(result));
            })
            .ok();
        if worker.is_none() {
            let _ = completion_sender.send(CatalogDiscoveryEvent::Completed(Err(
                "could not start catalog discovery worker".into(),
            )));
        }
        Self {
            receiver,
            cancellation,
            worker,
        }
    }
}

fn format_worker_panic(panic: Box<dyn Any + Send>) -> String {
    let detail = panic
        .downcast_ref::<String>()
        .map(String::as_str)
        .or_else(|| panic.downcast_ref::<&str>().copied())
        .unwrap_or("non-string panic payload");
    format!("catalog discovery worker panicked: {detail}")
}

impl Drop for CatalogDiscoveryTask {
    fn drop(&mut self) {
        self.cancellation.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CatalogConnector {
    HtmlAnchors,
    JsonFeed,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CatalogDefinition {
    pub id: String,
    pub producer: String,
    pub category: String,
    pub architecture: Option<String>,
    pub device_family: Option<String>,
    #[serde(default)]
    pub workspace_id: Option<String>,
    pub catalog_url: String,
    pub allowed_domains: Vec<String>,
    pub connector: CatalogConnector,
    pub access_note: Option<String>,
    pub enabled: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CatalogMatchStatus {
    UpToDate,
    UpdateAvailable,
    Missing,
    Duplicate,
    Partial,
    Unverified,
    Unsupported,
    RestrictedAccess,
    SourceUnreachable,
}

impl CatalogMatchStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::UpToDate => "UP_TO_DATE",
            Self::UpdateAvailable => "UPDATE_AVAILABLE",
            Self::Missing => "MISSING",
            Self::Duplicate => "DUPLICATE",
            Self::Partial => "PARTIAL",
            Self::Unverified => "UNVERIFIED",
            Self::Unsupported => "UNSUPPORTED",
            Self::RestrictedAccess => "RESTRICTED_ACCESS",
            Self::SourceUnreachable => "SOURCE_UNREACHABLE",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CatalogCandidate {
    pub id: String,
    pub catalog_id: String,
    pub producer: String,
    pub category: String,
    pub architecture: Option<String>,
    pub device_family: Option<String>,
    pub title: String,
    #[serde(default)]
    pub classification: CandidateClassification,
    #[serde(default)]
    pub metadata_provenance: std::collections::BTreeMap<String, MetadataProvenance>,
    #[serde(default)]
    pub resource_kind: CandidateResourceKind,
    #[serde(default)]
    pub logical_document_id: Option<String>,
    #[serde(default)]
    pub alternate_urls: Vec<String>,
    #[serde(default)]
    pub excluded: bool,
    pub publication_url: String,
    pub download_url: Option<String>,
    pub document_id: Option<String>,
    pub revision: Option<String>,
    pub publication_date: Option<String>,
    pub metadata_evidence_url: String,
    pub last_seen_unix: u64,
    pub status: CatalogMatchStatus,
    pub local_paths: Vec<String>,
    pub detail: String,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CandidateClassification {
    TechnicalDocument,
    PublicationPage,
    NavigationPage,
    CatalogPage,
    AdministrativeDocument,
    PromotionalMaterial,
    RestrictedAccess,
    OutOfScope,
    IrrelevantPage,
    #[default]
    UnverifiedCandidate,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum CandidateResourceKind {
    DownloadableFile,
    HtmlDocumentation,
    PortalIndex,
    NavigationLink,
    Irrelevant,
    #[default]
    Unverified,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum RevisionOrdering {
    Ordered,
    Ambiguous,
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LogicalDocumentGroup {
    pub logical_document_id: String,
    pub title: String,
    pub producer: String,
    pub category: String,
    pub architecture: Option<String>,
    pub device_family: Option<String>,
    pub current_revision: Option<String>,
    pub revision_ordering: RevisionOrdering,
    pub revisions: Vec<CatalogCandidate>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CatalogDiscoveryReport {
    pub catalog_id: String,
    pub status: CatalogMatchStatus,
    pub checked_at_unix: u64,
    pub candidates: usize,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
struct CatalogData {
    schema_version: u32,
    catalogs: Vec<CatalogDefinition>,
    candidates: Vec<CatalogCandidate>,
    reports: Vec<CatalogDiscoveryReport>,
    #[serde(default)]
    excluded_candidate_ids: Vec<String>,
}

#[derive(Debug)]
pub struct CatalogRegistry {
    path: PathBuf,
    data: CatalogData,
    baseline_hash: Option<String>,
}

impl CatalogRegistry {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, SourceError> {
        let path = path.into();
        let (mut data, baseline_hash) = match read_persisted_json(&path) {
            Ok(Some((bytes, digest))) => {
                let root: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
                    registry_error(&path, format!("invalid catalog JSON: {error}"))
                })?;
                if !root
                    .get("catalogs")
                    .is_some_and(serde_json::Value::is_array)
                {
                    return Err(registry_error(
                        &path,
                        "expected catalog registry schema containing a `catalogs` array; file was preserved",
                    ));
                }
                let data = serde_json::from_slice::<CatalogData>(&bytes).map_err(|error| {
                    registry_error(&path, format!("invalid catalog schema: {error}"))
                })?;
                (data, Some(digest))
            }
            Ok(None) => (
                CatalogData {
                    schema_version: 3,
                    catalogs: default_catalogs(),
                    candidates: Vec::new(),
                    reports: Vec::new(),
                    excluded_candidate_ids: Vec::new(),
                },
                None,
            ),
            Err(error) => {
                return Err(registry_error(
                    &path,
                    format!("cannot read catalog registry: {error}"),
                ));
            }
        };
        if !(1..=3).contains(&data.schema_version) {
            return Err(SourceError::Io(format!(
                "{}: unsupported catalog registry schema {}",
                path.display(),
                data.schema_version
            )));
        }
        let prior_version = data.schema_version;
        if prior_version < 3 {
            let excluded_ids = data.excluded_candidate_ids.clone();
            for candidate in &mut data.candidates {
                candidate.classification = classify_candidate(
                    &candidate.title,
                    candidate
                        .download_url
                        .as_deref()
                        .unwrap_or(&candidate.publication_url),
                );
                candidate.resource_kind = candidate_resource_kind(
                    candidate.classification,
                    candidate.download_url.as_deref(),
                );
                if matches!(
                    candidate.classification,
                    CandidateClassification::AdministrativeDocument
                        | CandidateClassification::PromotionalMaterial
                        | CandidateClassification::IrrelevantPage
                        | CandidateClassification::NavigationPage
                        | CandidateClassification::CatalogPage
                ) && candidate.status == CatalogMatchStatus::Missing
                {
                    candidate.status = CatalogMatchStatus::Unverified;
                    candidate.detail = "Legacy candidate reclassified as non-documentary; retained for review and not reported missing.".into();
                }
                candidate.logical_document_id = logical_document_id(
                    &candidate.producer,
                    &candidate.category,
                    candidate.architecture.as_deref(),
                    candidate.device_family.as_deref(),
                    candidate.document_id.as_deref(),
                    &candidate.title,
                );
                if candidate.alternate_urls.is_empty() {
                    candidate
                        .alternate_urls
                        .push(candidate.publication_url.clone());
                }
                if excluded_ids.contains(&candidate.id) {
                    candidate.excluded = true;
                }
            }
        }
        data.schema_version = 3;
        let mut registry = Self {
            path,
            data,
            baseline_hash,
        };
        if prior_version < 3 && registry.baseline_hash.is_some() {
            registry.save()?;
        }
        Ok(registry)
    }

    pub fn catalogs(&self) -> &[CatalogDefinition] {
        &self.data.catalogs
    }

    pub fn candidates(&self) -> &[CatalogCandidate] {
        &self.data.candidates
    }

    pub fn logical_documents(&self, catalog_id: Option<&str>) -> Vec<LogicalDocumentGroup> {
        group_logical_documents(self.candidates(), catalog_id)
    }

    pub fn set_candidate_excluded(
        &mut self,
        candidate_id: &str,
        excluded: bool,
    ) -> Result<(), SourceError> {
        let candidate = self
            .data
            .candidates
            .iter_mut()
            .find(|candidate| candidate.id == candidate_id)
            .ok_or(SourceError::SourceNotFound)?;
        candidate.excluded = excluded;
        if excluded {
            if !self
                .data
                .excluded_candidate_ids
                .iter()
                .any(|id| id == candidate_id)
            {
                self.data
                    .excluded_candidate_ids
                    .push(candidate_id.to_owned());
            }
        } else {
            self.data
                .excluded_candidate_ids
                .retain(|id| id != candidate_id);
        }
        self.save()
    }

    pub fn reports(&self) -> &[CatalogDiscoveryReport] {
        &self.data.reports
    }

    pub fn add_catalog(&mut self, catalog: CatalogDefinition) -> Result<(), SourceError> {
        validate_catalog(&catalog)?;
        if self
            .data
            .catalogs
            .iter()
            .any(|entry| entry.id == catalog.id)
        {
            return Err(SourceError::DuplicateId);
        }
        self.data.catalogs.push(catalog);
        self.data.catalogs.sort_by(|a, b| a.id.cmp(&b.id));
        self.save()
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> Result<(), SourceError> {
        let catalog = self
            .data
            .catalogs
            .iter_mut()
            .find(|catalog| catalog.id == id)
            .ok_or(SourceError::SourceNotFound)?;
        catalog.enabled = enabled;
        self.save()
    }

    pub fn record_discovery(
        &mut self,
        report: CatalogDiscoveryReport,
        candidates: Vec<CatalogCandidate>,
    ) -> Result<(), SourceError> {
        for mut candidate in candidates {
            if self.data.excluded_candidate_ids.contains(&candidate.id) {
                candidate.excluded = true;
            }
            if let Some(existing) = self
                .data
                .candidates
                .iter_mut()
                .find(|old| old.id == candidate.id)
            {
                let excluded = existing.excluded || candidate.excluded;
                let mut alternate_urls = existing.alternate_urls.clone();
                alternate_urls.extend(candidate.alternate_urls.clone());
                alternate_urls.sort();
                alternate_urls.dedup();
                *existing = candidate;
                existing.excluded = excluded;
                existing.alternate_urls = alternate_urls;
            } else {
                self.data.candidates.push(candidate);
            }
        }
        self.data.candidates.sort_by(|a, b| {
            a.producer
                .cmp(&b.producer)
                .then_with(|| a.title.cmp(&b.title))
                .then_with(|| a.id.cmp(&b.id))
        });
        self.data
            .reports
            .retain(|entry| entry.catalog_id != report.catalog_id);
        self.data.reports.push(report);
        self.save()
    }

    fn save(&mut self) -> Result<(), SourceError> {
        self.data.schema_version = 3;
        let bytes = serde_json::to_vec_pretty(&self.data)
            .map_err(|error| SourceError::Io(error.to_string()))?;
        self.baseline_hash = Some(write_persisted_json(
            &self.path,
            &bytes,
            self.baseline_hash.as_deref(),
        )?);
        Ok(())
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct CoverageQuery {
    pub producer: Option<String>,
    pub category: Option<String>,
    #[serde(default)]
    pub architecture: Option<String>,
    pub device_family: Option<String>,
    pub workspace_id: Option<String>,
    #[serde(default)]
    pub excluded_candidate_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct CoverageReport {
    pub query: CoverageQuery,
    pub known_catalogs: usize,
    pub checked_catalogs: usize,
    pub candidates: usize,
    pub counts: Vec<(String, usize)>,
    pub reports: Vec<CatalogDiscoveryReport>,
    pub coverage_determinable: bool,
    pub limitations: Vec<String>,
}

pub fn discover_catalog(
    registry_path: &Path,
    catalog_id: &str,
    local_documents: &[DocumentMetadata],
    policy: &AcquisitionPolicy,
) -> Result<CatalogDiscoveryReport, SourceError> {
    discover_catalog_with_cancellation(
        registry_path,
        catalog_id,
        local_documents,
        policy,
        &CancellationToken::default(),
        |_| {},
    )
}

pub(crate) fn discover_catalog_with_cancellation(
    registry_path: &Path,
    catalog_id: &str,
    local_documents: &[DocumentMetadata],
    policy: &AcquisitionPolicy,
    cancellation: &CancellationToken,
    mut progress: impl FnMut(CatalogDiscoveryPhase),
) -> Result<CatalogDiscoveryReport, SourceError> {
    if cancellation.is_cancelled() {
        return Err(SourceError::Cancelled);
    }
    let mut registry = CatalogRegistry::open(registry_path)?;
    let catalog = registry
        .catalogs()
        .iter()
        .find(|catalog| catalog.id == catalog_id && catalog.enabled)
        .cloned()
        .ok_or(SourceError::SourceNotFound)?;
    let checked_at = now_unix();
    progress(CatalogDiscoveryPhase::FetchingCatalog);
    let (http_status, content_type, body) = match fetch_catalog_page(
        &catalog.catalog_url,
        &catalog.allowed_domains,
        policy,
        cancellation,
    ) {
        Ok(response) => response,
        Err(error) => {
            if cancellation.is_cancelled() || error == SourceError::Cancelled {
                return Err(SourceError::Cancelled);
            }
            let report = CatalogDiscoveryReport {
                catalog_id: catalog.id,
                status: CatalogMatchStatus::SourceUnreachable,
                checked_at_unix: checked_at,
                candidates: 0,
                detail: error.to_string(),
            };
            registry.record_discovery(report.clone(), Vec::new())?;
            return Ok(report);
        }
    };
    if cancellation.is_cancelled() {
        return Err(SourceError::Cancelled);
    }
    if http_status == 401 || http_status == 403 {
        let report = CatalogDiscoveryReport {
            catalog_id: catalog.id,
            status: CatalogMatchStatus::RestrictedAccess,
            checked_at_unix: checked_at,
            candidates: 0,
            detail: format!(
                "Official catalog returned HTTP {http_status}; no access restrictions were bypassed."
            ),
        };
        registry.record_discovery(report.clone(), Vec::new())?;
        return Ok(report);
    }
    let normalized_content_type = content_type.to_ascii_lowercase();
    let content_type_matches = match catalog.connector {
        CatalogConnector::HtmlAnchors => {
            normalized_content_type.contains("text/html")
                || normalized_content_type.contains("application/xhtml+xml")
        }
        CatalogConnector::JsonFeed => {
            normalized_content_type.contains("application/json")
                || normalized_content_type.contains("+json")
        }
    };
    if !content_type_matches {
        let report = CatalogDiscoveryReport {
            catalog_id: catalog.id,
            status: CatalogMatchStatus::Unsupported,
            checked_at_unix: checked_at,
            candidates: 0,
            detail: format!(
                "Connector expected {:?}, received Content-Type {:?}; body was not parsed.",
                catalog.connector, content_type
            ),
        };
        registry.record_discovery(report.clone(), Vec::new())?;
        return Ok(report);
    }
    let parsed = match catalog.connector {
        CatalogConnector::HtmlAnchors => {
            parse_html_catalog(&catalog, &body, local_documents, checked_at)?
        }
        CatalogConnector::JsonFeed => {
            parse_json_catalog(&catalog, &body, local_documents, checked_at)?
        }
    };
    let status = if parsed
        .iter()
        .any(|candidate| candidate.status == CatalogMatchStatus::Partial)
    {
        CatalogMatchStatus::Partial
    } else {
        CatalogMatchStatus::Unverified
    };
    let report = CatalogDiscoveryReport {
        catalog_id: catalog.id,
        status,
        checked_at_unix: checked_at,
        candidates: parsed.len(),
        detail: format!(
            "Read {http_status}; {} candidate link(s). Titles and links are discovery evidence only; revisions and authenticity remain unverified unless independently attested.",
            parsed.len()
        ),
    };
    if cancellation.is_cancelled() {
        return Err(SourceError::Cancelled);
    }
    progress(CatalogDiscoveryPhase::RecordingCandidates);
    registry.record_discovery(report.clone(), parsed)?;
    Ok(report)
}

pub fn parse_html_catalog(
    catalog: &CatalogDefinition,
    html: &str,
    local_documents: &[DocumentMetadata],
    checked_at_unix: u64,
) -> Result<Vec<CatalogCandidate>, SourceError> {
    validate_catalog(catalog)?;
    if catalog.connector != CatalogConnector::HtmlAnchors {
        return Err(SourceError::InvalidResponse(
            "selected connector is not HtmlAnchors".into(),
        ));
    }
    let base = reqwest::Url::parse(&catalog.catalog_url).map_err(|_| SourceError::InvalidUrl)?;
    let anchor = Selector::parse("a[href]")
        .map_err(|error| SourceError::InvalidResponse(error.to_string()))?;
    let document = Html::parse_document(html);
    let mut seen = BTreeSet::new();
    let mut candidates = Vec::new();
    for element in document.select(&anchor) {
        let title = clean_title(&element.text().collect::<String>());
        let title_key = normalize_title(&title);
        let Some(href) = element.value().attr("href") else {
            continue;
        };
        if title.is_empty() || title.len() > 400 {
            continue;
        }
        let Ok(url) = base.join(href) else { continue };
        if url.scheme() != "https"
            || !domain_allowed(url.host_str().unwrap_or_default(), &catalog.allowed_domains)
        {
            continue;
        }
        let publication_url = canonical_catalog_url(url.clone());
        let document_id = element
            .value()
            .attr("data-document-id")
            .or_else(|| element.value().attr("data-publication-id"))
            .map(str::to_owned);
        let download_url = element
            .value()
            .attr("data-download-url")
            .map(|link| checked_catalog_link(catalog, link))
            .transpose()?
            .or_else(|| has_direct_document_url(&publication_url).then(|| publication_url.clone()));
        let revision = element.value().attr("data-revision").map(str::to_owned);
        let publication_date = element
            .value()
            .attr("data-publication-date")
            .map(str::to_owned);
        let mut classification =
            classify_candidate(&title, download_url.as_deref().unwrap_or(&publication_url));
        if classification == CandidateClassification::PublicationPage
            && document_id.is_some()
            && revision.is_some()
        {
            classification = CandidateClassification::TechnicalDocument;
        }
        if !seen.insert(publication_url.clone()) {
            continue;
        }
        let local = local_documents
            .iter()
            .filter(|document| {
                normalize_title(&document.title) == title_key
                    || normalize_title(&document.name) == title_key
                    || document.path.eq_ignore_ascii_case(url.path())
                    || document_id
                        .as_ref()
                        .is_some_and(|id| document.publication_id.as_ref() == Some(id))
            })
            .collect::<Vec<_>>();
        let (status, detail, local_paths) = if !local.is_empty() {
            classify_local_match(&local, revision.as_deref())
        } else if classification == CandidateClassification::TechnicalDocument
            && (document_id.is_some() && element.value().attr("data-revision").is_some()
                || download_url.as_deref().is_some_and(has_direct_document_url))
        {
            (CatalogMatchStatus::Missing, "An official catalog exposed a direct technical document URL; no matching local publication ID, title or path was found. Catalog completeness is not established.".into(), Vec::new())
        } else {
            (CatalogMatchStatus::Unverified, "Catalog link is not a uniquely identified technical document; it is retained for review and is not reported as missing.".into(), Vec::new())
        };
        let logical_id = logical_document_id(
            &catalog.producer,
            &catalog.category,
            catalog.architecture.as_deref(),
            catalog.device_family.as_deref(),
            document_id.as_deref(),
            &title,
        );
        let id = stable_candidate_id(
            &catalog.id,
            logical_id.as_deref(),
            revision.as_deref(),
            &publication_url,
        );
        let metadata_document_id = document_id;
        let mut metadata_provenance = std::collections::BTreeMap::new();
        metadata_provenance.insert("title_text".into(), MetadataProvenance::SourceAttested);
        metadata_provenance.insert("producer".into(), MetadataProvenance::MaintainerEntered);
        metadata_provenance.insert("category".into(), MetadataProvenance::MaintainerEntered);
        if metadata_document_id.is_some() {
            metadata_provenance.insert("document_id".into(), MetadataProvenance::SourceAttested);
        }
        if revision.is_some() {
            metadata_provenance.insert("revision".into(), MetadataProvenance::SourceAttested);
        }
        if publication_date.is_some() {
            metadata_provenance.insert(
                "publication_date".into(),
                MetadataProvenance::SourceAttested,
            );
        }
        if element.value().attr("data-download-url").is_some() {
            metadata_provenance.insert("download_url".into(), MetadataProvenance::SourceAttested);
        } else if download_url.is_some() {
            metadata_provenance.insert("download_url".into(), MetadataProvenance::Inferred);
        }
        let resource_kind = candidate_resource_kind(classification, download_url.as_deref());
        let candidate = CatalogCandidate {
            id,
            catalog_id: catalog.id.clone(),
            producer: catalog.producer.clone(),
            category: catalog.category.clone(),
            architecture: catalog.architecture.clone(),
            device_family: catalog.device_family.clone(),
            title,
            classification,
            metadata_provenance,
            resource_kind,
            logical_document_id: logical_id,
            alternate_urls: vec![publication_url.clone()],
            excluded: false,
            publication_url,
            download_url,
            document_id: metadata_document_id,
            revision,
            publication_date,
            metadata_evidence_url: catalog.catalog_url.clone(),
            last_seen_unix: checked_at_unix,
            status,
            local_paths,
            detail,
        };
        merge_candidate(&mut candidates, candidate);
    }
    Ok(candidates)
}

/// Parses the configurable JSON feed contract: a top-level array of objects with `title`,
/// `url`, and optional explicit `download_url`, `document_id`, `revision`, and `publication_date`.
/// Values are considered source-attested only because they are present in the fetched feed body.
pub fn parse_json_catalog(
    catalog: &CatalogDefinition,
    json: &str,
    local_documents: &[DocumentMetadata],
    checked_at_unix: u64,
) -> Result<Vec<CatalogCandidate>, SourceError> {
    validate_catalog(catalog)?;
    if catalog.connector != CatalogConnector::JsonFeed {
        return Err(SourceError::InvalidResponse(
            "selected connector is not JsonFeed".into(),
        ));
    }
    let value: serde_json::Value = serde_json::from_str(json)
        .map_err(|error| SourceError::InvalidResponse(format!("invalid catalog JSON: {error}")))?;
    let entries = value
        .as_array()
        .ok_or_else(|| SourceError::InvalidResponse("JSON catalog root must be an array".into()))?;
    let mut candidates = Vec::new();
    let mut seen = BTreeSet::new();
    for entry in entries {
        let Some(title) = entry
            .get("title")
            .and_then(serde_json::Value::as_str)
            .map(clean_title)
            .filter(|title| !title.is_empty())
        else {
            continue;
        };
        let Some(url_text) = entry.get("url").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let publication_url = canonical_catalog_url(
            reqwest::Url::parse(&checked_catalog_link(catalog, url_text)?)
                .map_err(|_| SourceError::InvalidUrl)?,
        );
        let download_url = entry
            .get("download_url")
            .and_then(serde_json::Value::as_str)
            .map(|url| checked_catalog_link(catalog, url))
            .transpose()?;
        if !seen.insert(publication_url.clone()) {
            continue;
        }
        let document_id = entry
            .get("document_id")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let revision = entry
            .get("revision")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let publication_date = entry
            .get("publication_date")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned);
        let mut classification =
            classify_candidate(&title, download_url.as_deref().unwrap_or(&publication_url));
        if classification == CandidateClassification::PublicationPage
            && document_id.is_some()
            && revision.is_some()
        {
            classification = CandidateClassification::TechnicalDocument;
        }
        let mut metadata_provenance = std::collections::BTreeMap::new();
        metadata_provenance.insert("title_text".into(), MetadataProvenance::SourceAttested);
        metadata_provenance.insert("producer".into(), MetadataProvenance::MaintainerEntered);
        metadata_provenance.insert("category".into(), MetadataProvenance::MaintainerEntered);
        metadata_provenance.insert("publication_url".into(), MetadataProvenance::SourceAttested);
        if document_id.is_some() {
            metadata_provenance.insert("document_id".into(), MetadataProvenance::SourceAttested);
        }
        if revision.is_some() {
            metadata_provenance.insert("revision".into(), MetadataProvenance::SourceAttested);
        }
        if publication_date.is_some() {
            metadata_provenance.insert(
                "publication_date".into(),
                MetadataProvenance::SourceAttested,
            );
        }
        if entry.get("download_url").is_some() {
            metadata_provenance.insert("download_url".into(), MetadataProvenance::SourceAttested);
        }
        let title_key = normalize_title(&title);
        let local = local_documents
            .iter()
            .filter(|document| {
                document_id
                    .as_ref()
                    .is_some_and(|id| document.publication_id.as_ref() == Some(id))
                    || normalize_title(&document.title) == title_key
                    || normalize_title(&document.name) == title_key
            })
            .collect::<Vec<_>>();
        let (mut status, mut detail, local_paths) =
            classify_local_match(&local, revision.as_deref());
        if local.is_empty()
            && !(classification == CandidateClassification::TechnicalDocument
                && (document_id.is_some() && revision.is_some()
                    || download_url.as_deref().is_some_and(has_direct_document_url)))
        {
            status = CatalogMatchStatus::Unverified;
            detail = "Catalog entry lacks sufficient document identity or a direct technical artifact URL; it is not classified as missing.".into();
        }
        let logical_id = logical_document_id(
            &catalog.producer,
            &catalog.category,
            catalog.architecture.as_deref(),
            catalog.device_family.as_deref(),
            document_id.as_deref(),
            &title,
        );
        let id = stable_candidate_id(
            &catalog.id,
            logical_id.as_deref(),
            revision.as_deref(),
            &publication_url,
        );
        let resource_kind = candidate_resource_kind(classification, download_url.as_deref());
        let candidate = CatalogCandidate {
            id,
            catalog_id: catalog.id.clone(),
            producer: catalog.producer.clone(),
            category: catalog.category.clone(),
            architecture: catalog.architecture.clone(),
            device_family: catalog.device_family.clone(),
            title,
            classification,
            metadata_provenance,
            resource_kind,
            logical_document_id: logical_id,
            alternate_urls: vec![publication_url.clone()],
            excluded: false,
            publication_url,
            download_url,
            document_id,
            revision,
            publication_date,
            metadata_evidence_url: catalog.catalog_url.clone(),
            last_seen_unix: checked_at_unix,
            status,
            local_paths,
            detail,
        };
        merge_candidate(&mut candidates, candidate);
    }
    Ok(candidates)
}

fn checked_catalog_link(catalog: &CatalogDefinition, link: &str) -> Result<String, SourceError> {
    let base = reqwest::Url::parse(&catalog.catalog_url).map_err(|_| SourceError::InvalidUrl)?;
    let url = base.join(link).map_err(|_| SourceError::InvalidUrl)?;
    if url.scheme() != "https"
        || !domain_allowed(url.host_str().unwrap_or_default(), &catalog.allowed_domains)
    {
        return Err(SourceError::InvalidUrl);
    }
    Ok(url.to_string())
}

fn classify_local_match(
    local: &[&DocumentMetadata],
    published_revision: Option<&str>,
) -> (CatalogMatchStatus, String, Vec<String>) {
    if local.is_empty() {
        return (
            CatalogMatchStatus::Missing,
            "No matching local publication ID or normalized title was found.".into(),
            Vec::new(),
        );
    }
    let paths = local
        .iter()
        .map(|document| document.path.clone())
        .collect::<Vec<_>>();
    let hashes = local
        .iter()
        .filter_map(|document| document.sha256.as_deref())
        .collect::<BTreeSet<_>>();
    if local.len() > 1 && hashes.len() < local.len() {
        return (
            CatalogMatchStatus::Duplicate,
            "Multiple matching local records include identical SHA256 content.".into(),
            paths,
        );
    }
    if local.len() > 1 {
        return (CatalogMatchStatus::Partial, "Multiple local revisions match; the catalog entry does not identify a unique local revision.".into(), paths);
    }
    let Some(published_revision) = published_revision else {
        return (
            CatalogMatchStatus::Unverified,
            "A local title/ID match exists, but the catalog did not attest a revision.".into(),
            paths,
        );
    };
    match local[0].revision.as_deref() {
        Some(local_revision) if local_revision == published_revision => (
            CatalogMatchStatus::UpToDate,
            "Local and catalog revisions match exactly.".into(),
            paths,
        ),
        Some(local_revision)
            if compare_numeric_revision(published_revision, local_revision)
                .is_some_and(|ordering| ordering.is_gt()) =>
        {
            (
                CatalogMatchStatus::UpdateAvailable,
                "The catalog revision is numerically newer than the local revision.".into(),
                paths,
            )
        }
        Some(_) => (
            CatalogMatchStatus::Unverified,
            "Revision strings differ and cannot be safely ordered as numeric dotted revisions."
                .into(),
            paths,
        ),
        None => (
            CatalogMatchStatus::Unverified,
            "Local revision metadata is missing.".into(),
            paths,
        ),
    }
}

pub(crate) fn compare_numeric_revision(left: &str, right: &str) -> Option<std::cmp::Ordering> {
    let parse = |value: &str| {
        let mut parts = value
            .split('.')
            .map(str::parse::<u64>)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        while parts.len() > 1 && parts.last() == Some(&0) {
            parts.pop();
        }
        Some(parts)
    };
    let left = parse(left.trim_start_matches(['v', 'V']))?;
    let right = parse(right.trim_start_matches(['v', 'V']))?;
    Some(left.cmp(&right))
}

pub fn build_coverage_report(registry: &CatalogRegistry, query: CoverageQuery) -> CoverageReport {
    let applies = |catalog: &&CatalogDefinition| {
        query
            .producer
            .as_ref()
            .is_none_or(|value| catalog.producer.eq_ignore_ascii_case(value))
            && query
                .category
                .as_ref()
                .is_none_or(|value| catalog.category.eq_ignore_ascii_case(value))
            && query.architecture.as_ref().is_none_or(|value| {
                catalog
                    .architecture
                    .as_deref()
                    .is_some_and(|architecture| architecture.eq_ignore_ascii_case(value))
            })
            && query.device_family.as_ref().is_none_or(|value| {
                catalog
                    .device_family
                    .as_deref()
                    .is_some_and(|family| family.eq_ignore_ascii_case(value))
            })
            && query.workspace_id.as_ref().is_none_or(|value| {
                catalog
                    .workspace_id
                    .as_ref()
                    .is_none_or(|workspace| workspace == value)
            })
    };
    let catalogs = registry
        .catalogs()
        .iter()
        .filter(applies)
        .collect::<Vec<_>>();
    let reports = registry
        .reports()
        .iter()
        .filter(|report| {
            catalogs
                .iter()
                .any(|catalog| catalog.id == report.catalog_id)
        })
        .cloned()
        .collect::<Vec<_>>();
    let candidates = registry
        .candidates()
        .iter()
        .filter(|candidate| {
            catalogs
                .iter()
                .any(|catalog| catalog.id == candidate.catalog_id)
                && !candidate.excluded
                && !query
                    .excluded_candidate_ids
                    .iter()
                    .any(|id| id == &candidate.id)
        })
        .collect::<Vec<_>>();
    let mut counts = std::collections::BTreeMap::<String, usize>::new();
    for candidate in &candidates {
        *counts.entry(candidate.status.as_str().into()).or_default() += 1;
    }
    let checked_catalogs = reports.len();
    CoverageReport {
        query,
        known_catalogs: catalogs.len(),
        checked_catalogs,
        candidates: candidates.len(),
        counts: counts.into_iter().collect(),
        reports,
        coverage_determinable: !catalogs.is_empty() && checked_catalogs == catalogs.len(),
        limitations: vec![
            "Catalog connectors see only links exposed by the configured page; they do not prove that the catalog is complete.".into(),
            "Revision and publication date remain UNKNOWN unless the connector extracts explicit source metadata.".into(),
            "Workspace-scoped source filtering is reserved in the query contract; the source registry currently scopes records, not catalog definitions.".into(),
        ],
    }
}

fn validate_catalog(catalog: &CatalogDefinition) -> Result<(), SourceError> {
    if catalog.id.trim().is_empty()
        || catalog.producer.trim().is_empty()
        || catalog.allowed_domains.is_empty()
    {
        return Err(SourceError::InvalidResponse(
            "catalog ID, producer and allowed domains are required".into(),
        ));
    }
    let url = reqwest::Url::parse(&catalog.catalog_url).map_err(|_| SourceError::InvalidUrl)?;
    if url.scheme() != "https"
        || !domain_allowed(url.host_str().unwrap_or_default(), &catalog.allowed_domains)
    {
        return Err(SourceError::InvalidUrl);
    }
    Ok(())
}

fn domain_allowed(host: &str, domains: &[String]) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    domains.iter().any(|domain| {
        let domain = domain
            .trim_start_matches("*.")
            .trim_end_matches('.')
            .to_ascii_lowercase();
        host == domain || host.ends_with(&format!(".{domain}"))
    })
}

pub(crate) fn classify_candidate(title: &str, url: &str) -> CandidateClassification {
    let value = normalize_title(title);
    let path = reqwest::Url::parse(url)
        .ok()
        .map(|url| url.path().to_ascii_lowercase())
        .unwrap_or_default();
    if [
        "cookie policy",
        "cookies",
        "privacy policy",
        "terms of use",
        "terms and conditions",
        "legal notice",
        "contact us",
        "account login",
        "sign in",
        "register account",
        "social media",
        "facebook",
        "linkedin",
        "youtube",
        "x.com",
    ]
    .iter()
    .any(|needle| value.contains(needle) || path.contains(&needle.replace(' ', "-")))
    {
        return CandidateClassification::IrrelevantPage;
    }
    if [
        "uk tax",
        "supply chain transparency",
        "enterprise ai reference stack",
        "press release",
        "newsroom",
        "careers",
        "marketing",
        "sponsorship",
        "webinar",
        "case study",
    ]
    .iter()
    .any(|needle| value.contains(needle))
    {
        return CandidateClassification::PromotionalMaterial;
    }
    if [
        "governance",
        "tax strategy",
        "supply chain",
        "product specifications",
        "investor",
        "financial",
        "compliance",
        "governance documents",
        "tax",
    ]
    .iter()
    .any(|needle| value.contains(needle))
    {
        return CandidateClassification::AdministrativeDocument;
    }
    if value.contains("catalog") || value.contains("catalogue") {
        return CandidateClassification::CatalogPage;
    }
    let title_is_generic = [
        "documentation",
        "documents",
        "resources",
        "products",
        "support",
        "downloads",
        "home",
        "catalog",
        "product specifications",
    ]
    .iter()
    .any(|needle| value == *needle);
    let technical_terms = [
        "specification",
        "programmer reference",
        "optimization",
        "architecture manual",
        "isa reference",
        "instruction set",
        "register reference",
        "datasheet",
        "errata",
        "uefi",
        "acpi",
        "pcie",
        "pci express",
        "x2apic",
        "apic",
        "nvme",
        "usb",
        "vulkan",
        "zen ",
        "rdna",
        "geforce",
        "intel sdm",
        "amd64",
    ];
    if has_direct_document_url(url) && !title_is_generic {
        CandidateClassification::TechnicalDocument
    } else if technical_terms.iter().any(|needle| value.contains(needle)) {
        CandidateClassification::PublicationPage
    } else if title_is_generic {
        CandidateClassification::NavigationPage
    } else {
        CandidateClassification::UnverifiedCandidate
    }
}

pub(crate) fn candidate_resource_kind(
    classification: CandidateClassification,
    download_url: Option<&str>,
) -> CandidateResourceKind {
    if matches!(
        classification,
        CandidateClassification::AdministrativeDocument
            | CandidateClassification::PromotionalMaterial
            | CandidateClassification::IrrelevantPage
            | CandidateClassification::OutOfScope
    ) {
        return CandidateResourceKind::Irrelevant;
    }
    if download_url.is_some_and(has_direct_document_url) {
        return CandidateResourceKind::DownloadableFile;
    }
    match classification {
        CandidateClassification::PublicationPage | CandidateClassification::TechnicalDocument => {
            CandidateResourceKind::HtmlDocumentation
        }
        CandidateClassification::CatalogPage => CandidateResourceKind::PortalIndex,
        CandidateClassification::NavigationPage => CandidateResourceKind::NavigationLink,
        _ => CandidateResourceKind::Unverified,
    }
}

fn logical_document_id(
    producer: &str,
    category: &str,
    architecture: Option<&str>,
    family: Option<&str>,
    publication_id: Option<&str>,
    title: &str,
) -> Option<String> {
    let identity =
        if let Some(publication_id) = publication_id.filter(|value| !value.trim().is_empty()) {
            format!(
                "{}|id:{}",
                normalize_title(producer),
                normalize_title(publication_id)
            )
        } else {
            let normalized = normalize_title(title);
            if normalized.len() < 5
                || matches!(
                    classify_candidate(title, "https://example.invalid/"),
                    CandidateClassification::NavigationPage
                        | CandidateClassification::CatalogPage
                        | CandidateClassification::AdministrativeDocument
                        | CandidateClassification::PromotionalMaterial
                        | CandidateClassification::IrrelevantPage
                )
            {
                return None;
            }
            format!(
                "{}|{}|{}|{}|{}",
                normalize_title(producer),
                normalize_title(category),
                architecture.map(normalize_title).unwrap_or_default(),
                family.map(normalize_title).unwrap_or_default(),
                normalized,
            )
        };
    let digest = sha2::Sha256::digest(identity.as_bytes());
    Some(format!(
        "logical-{}",
        digest
            .iter()
            .take(16)
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    ))
}

fn stable_candidate_id(
    catalog: &str,
    logical_id: Option<&str>,
    revision: Option<&str>,
    url: &str,
) -> String {
    let identity = match logical_id {
        Some(logical_id) => format!(
            "{logical_id}|{}",
            revision
                .map(normalize_title)
                .unwrap_or_else(|| "revision-unknown".into())
        ),
        None => url.to_owned(),
    };
    stable_id(catalog, &identity)
}

fn merge_candidate(candidates: &mut Vec<CatalogCandidate>, mut candidate: CatalogCandidate) {
    if let Some(existing) = candidates
        .iter_mut()
        .find(|existing| existing.id == candidate.id)
    {
        existing
            .alternate_urls
            .append(&mut candidate.alternate_urls);
        existing.alternate_urls.sort();
        existing.alternate_urls.dedup();
        if existing.download_url.is_none() {
            existing.download_url = candidate.download_url;
        }
        if existing.document_id.is_none() {
            existing.document_id = candidate.document_id;
        }
        if existing.publication_date.is_none() {
            existing.publication_date = candidate.publication_date;
        }
        if candidate.status == CatalogMatchStatus::UpdateAvailable
            || candidate.status == CatalogMatchStatus::UpToDate
        {
            existing.status = candidate.status;
            existing.local_paths = candidate.local_paths;
            existing.detail = candidate.detail;
        }
    } else {
        candidate.alternate_urls.sort();
        candidate.alternate_urls.dedup();
        candidates.push(candidate);
    }
}

/// Groups discovery rows by logical publication while retaining revision and URL evidence.
/// A current revision is returned only when all grouped records have comparable, known values.
pub fn group_logical_documents(
    candidates: &[CatalogCandidate],
    catalog_id: Option<&str>,
) -> Vec<LogicalDocumentGroup> {
    let mut groups = BTreeMap::<String, Vec<CatalogCandidate>>::new();
    for candidate in candidates
        .iter()
        .filter(|candidate| catalog_id.is_none_or(|id| candidate.catalog_id == id))
    {
        let identity = candidate_logical_identity(candidate);
        groups.entry(identity).or_default().push(candidate.clone());
    }
    let mut output = groups
        .into_iter()
        .map(|(logical_document_id, mut revisions)| {
            revisions.sort_by(|left, right| {
                match (left.revision.as_deref(), right.revision.as_deref()) {
                    (Some(left), Some(right)) => compare_numeric_revision(right, left)
                        .unwrap_or_else(|| left.cmp(right))
                        .then_with(|| left.cmp(right)),
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => left.id.cmp(&right.id),
                }
            });
            let has_unknown_revision = revisions.iter().any(|candidate| {
                candidate
                    .revision
                    .as_deref()
                    .is_none_or(|value| value.trim().is_empty())
            });
            let distinct = revisions
                .iter()
                .filter_map(|candidate| {
                    candidate
                        .revision
                        .as_deref()
                        .filter(|value| !value.trim().is_empty())
                })
                .collect::<BTreeSet<_>>();
            let all_numeric = distinct
                .iter()
                .all(|revision| compare_numeric_revision(revision, revision).is_some());
            let (current_revision, revision_ordering) = if distinct.is_empty() {
                (None, RevisionOrdering::Unknown)
            } else if has_unknown_revision {
                (None, RevisionOrdering::Ambiguous)
            } else if all_numeric {
                (
                    revisions
                        .iter()
                        .find_map(|candidate| candidate.revision.clone()),
                    RevisionOrdering::Ordered,
                )
            } else if distinct.len() == 1 {
                (
                    distinct.first().map(|value| (*value).to_owned()),
                    RevisionOrdering::Ordered,
                )
            } else {
                (None, RevisionOrdering::Ambiguous)
            };
            let first = revisions
                .iter()
                .min_by(|left, right| {
                    normalize_title(&left.producer)
                        .cmp(&normalize_title(&right.producer))
                        .then_with(|| left.producer.cmp(&right.producer))
                        .then_with(|| {
                            normalize_title(&left.title).cmp(&normalize_title(&right.title))
                        })
                        .then_with(|| left.title.cmp(&right.title))
                        .then_with(|| left.id.cmp(&right.id))
                })
                .expect("groups are non-empty");
            LogicalDocumentGroup {
                logical_document_id,
                title: first.title.clone(),
                producer: first.producer.clone(),
                category: first.category.clone(),
                architecture: first.architecture.clone(),
                device_family: first.device_family.clone(),
                current_revision,
                revision_ordering,
                revisions,
            }
        })
        .collect::<Vec<_>>();
    output.sort_by(|left, right| {
        left.producer
            .cmp(&right.producer)
            .then_with(|| left.title.cmp(&right.title))
    });
    output
}

/// Candidate identity precedence is explicit logical ID, producer plus publication ID,
/// complete normalized producer/category/architecture/family/title metadata, then candidate ID.
/// Revision values and URLs never participate in logical identity.
fn candidate_logical_identity(candidate: &CatalogCandidate) -> String {
    if let Some(identity) = candidate
        .logical_document_id
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
    {
        return format!("logical:{}", normalize_title(identity));
    }
    let producer = normalize_title(&candidate.producer);
    if !producer.is_empty()
        && let Some(document_id) = candidate
            .document_id
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
    {
        return format!("publication:{}|{}", producer, normalize_title(document_id));
    }
    normalized_metadata_identity(
        &candidate.producer,
        &candidate.category,
        candidate.architecture.as_deref(),
        candidate.device_family.as_deref(),
        &candidate.title,
    )
    .unwrap_or_else(|| format!("candidate:{}:{}", candidate.catalog_id, candidate.id))
}

pub(crate) fn normalized_metadata_identity(
    producer: &str,
    category: &str,
    architecture: Option<&str>,
    family: Option<&str>,
    title: &str,
) -> Option<String> {
    let producer = normalize_title(producer);
    let category = normalize_title(category);
    let title = normalize_title(title);
    if producer.is_empty() || category.is_empty() || title.len() < 5 {
        return None;
    }
    Some(format!(
        "metadata:{producer}|{category}|{}|{}|{title}",
        architecture.map(normalize_title).unwrap_or_default(),
        family.map(normalize_title).unwrap_or_default(),
    ))
}

fn has_direct_document_url(value: &str) -> bool {
    let path = reqwest::Url::parse(value)
        .ok()
        .map(|url| url.path().to_ascii_lowercase())
        .unwrap_or_default();
    [
        ".pdf", ".xml", ".zip", ".xlsx", ".csv", ".json", ".md", ".txt",
    ]
    .iter()
    .any(|extension| path.ends_with(extension))
}

fn canonical_catalog_url(mut url: reqwest::Url) -> String {
    url.set_fragment(None);
    let mut pairs = url
        .query_pairs()
        .filter(|(key, _)| {
            !key.to_ascii_lowercase().starts_with("utm_")
                && !matches!(
                    key.to_ascii_lowercase().as_str(),
                    "gclid" | "fbclid" | "ref" | "source"
                )
        })
        .map(|(key, value)| (key.into_owned(), value.into_owned()))
        .collect::<Vec<_>>();
    pairs.sort();
    url.set_query(None);
    if !pairs.is_empty() {
        url.query_pairs_mut().extend_pairs(pairs);
    }
    if url.path().len() > 1 && url.path().ends_with('/') {
        let trimmed = url.path().trim_end_matches('/').to_owned();
        url.set_path(&trimmed);
    }
    url.to_string()
}

fn normalize_title(value: &str) -> String {
    clean_title(value).to_ascii_lowercase()
}

fn clean_title(value: &str) -> String {
    value
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_owned()
}

fn stable_id(catalog: &str, url: &str) -> String {
    let digest = sha2::Sha256::digest(format!("{catalog}\n{url}").as_bytes());
    format!(
        "{}-{}",
        catalog,
        digest
            .iter()
            .take(12)
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>()
    )
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn default_catalogs() -> Vec<CatalogDefinition> {
    let entries = [
        (
            "intel-cpu",
            "Intel",
            "CPU architecture and optimization",
            Some("x86-64"),
            None,
            "https://www.intel.com/content/www/us/en/developer/articles/technical/intel-sdm.html",
            vec!["intel.com", "www.intel.com"],
        ),
        (
            "amd-cpu",
            "AMD",
            "CPU architecture and optimization",
            Some("x86-64"),
            None,
            "https://www.amd.com/en/developer/browse-by-resource-type/documentation.html",
            vec!["amd.com", "docs.amd.com"],
        ),
        (
            "nvidia-gpu",
            "NVIDIA",
            "CUDA programming documentation",
            None,
            Some("GPU"),
            "https://docs.nvidia.com/cuda/cuda-programming-guide/index.html",
            vec!["nvidia.com", "developer.nvidia.com", "docs.nvidia.com"],
        ),
        (
            "radeon-gpu",
            "AMD Radeon",
            "GPU ISA and programming",
            None,
            Some("Radeon GPU"),
            "https://gpuopen.com/amd-gpu-architecture-programming-documentation/",
            vec!["gpuopen.com", "amd.com"],
        ),
        (
            "uefi-forum",
            "UEFI Forum",
            "Firmware standards",
            None,
            None,
            "https://uefi.org/specifications",
            vec!["uefi.org"],
        ),
        (
            "usb-if",
            "USB-IF",
            "USB standards",
            None,
            None,
            "https://www.usb.org/documents",
            vec!["usb.org"],
        ),
        (
            "pci-sig",
            "PCI-SIG",
            "PCI and PCI Express",
            None,
            None,
            "https://pcisig.com/specifications",
            vec!["pcisig.com"],
        ),
        (
            "khronos",
            "Khronos Group",
            "Graphics and compute APIs",
            None,
            None,
            "https://registry.khronos.org/",
            vec!["khronos.org"],
        ),
        (
            "nvme",
            "NVM Express",
            "Storage standards",
            None,
            None,
            "https://nvmexpress.org/specifications/",
            vec!["nvmexpress.org"],
        ),
        (
            "tcg-tpm",
            "Trusted Computing Group",
            "TPM standards",
            None,
            None,
            "https://www.trustedcomputinggroup.org/resources/documents/tpm-library-specification",
            vec!["trustedcomputinggroup.org"],
        ),
        (
            "oasis-virtio",
            "OASIS",
            "Virtual I/O standards",
            None,
            None,
            "https://www.oasis-open.org/tc-virtio/",
            vec!["oasis-open.org", "docs.oasis-open.org"],
        ),
        (
            "riscv",
            "RISC-V International",
            "ISA standards",
            Some("RISC-V"),
            None,
            "https://riscv.org/specifications/ratified/",
            vec!["riscv.org", "docs.riscv.org"],
        ),
        (
            "arm",
            "Arm",
            "Architecture and processor documentation",
            Some("Arm"),
            None,
            "https://developer.arm.com/documentation",
            vec!["arm.com", "developer.arm.com"],
        ),
    ];
    entries.into_iter().map(|(id, producer, category, architecture, family, url, domains)| CatalogDefinition {
        id: id.into(), producer: producer.into(), category: category.into(), architecture: architecture.map(str::to_owned), device_family: family.map(str::to_owned), workspace_id: None, catalog_url: url.into(), allowed_domains: domains.into_iter().map(str::to_owned).collect(), connector: CatalogConnector::HtmlAnchors, access_note: match id { "pci-sig" => Some("Access to full PCI/PCIe specifications is member- or purchase-restricted; public catalog discovery only. No access bypass.".into()), "uefi-forum" => Some("UEFI Forum terms state downloads are for reading only absent a separate license; acquisition is not authorized by discovery.".into()), _ => None }, enabled: true,
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{Duration, Instant},
    };

    fn wait_for_completion(task: &CatalogDiscoveryTask) -> CatalogDiscoveryEvent {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match task.try_recv() {
                Ok(event @ CatalogDiscoveryEvent::Completed(_)) => return event,
                Ok(_) | Err(TryRecvError::Empty) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(TryRecvError::Disconnected) => panic!("task disconnected before completion"),
                other => panic!("task timed out: {other:?}"),
            }
        }
    }

    fn wait_for_event(task: &CatalogDiscoveryTask) -> CatalogDiscoveryEvent {
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            match task.try_recv() {
                Ok(event) => return event,
                Err(TryRecvError::Empty) if Instant::now() < deadline => {
                    thread::sleep(Duration::from_millis(2));
                }
                Err(TryRecvError::Disconnected) => panic!("task disconnected before event"),
                other => panic!("task timed out: {other:?}"),
            }
        }
    }

    #[test]
    fn catalog_task_reports_progress_and_completion_or_error() {
        let report = || CatalogDiscoveryReport {
            catalog_id: "synthetic".into(),
            status: CatalogMatchStatus::Unverified,
            checked_at_unix: 1,
            candidates: 2,
            detail: "synthetic fixture".into(),
        };
        let success = CatalogDiscoveryTask::start(move |_, sender| {
            sender
                .send(CatalogDiscoveryEvent::Progress(
                    CatalogDiscoveryPhase::LoadingLocalIndex,
                ))
                .unwrap();
            sender
                .send(CatalogDiscoveryEvent::Progress(
                    CatalogDiscoveryPhase::FetchingCatalog,
                ))
                .unwrap();
            Ok(report())
        });
        assert_eq!(
            wait_for_event(&success),
            CatalogDiscoveryEvent::Progress(CatalogDiscoveryPhase::LoadingLocalIndex)
        );
        assert_eq!(
            wait_for_event(&success),
            CatalogDiscoveryEvent::Progress(CatalogDiscoveryPhase::FetchingCatalog)
        );
        assert_eq!(
            wait_for_completion(&success),
            CatalogDiscoveryEvent::Completed(Ok(report()))
        );

        let failure = CatalogDiscoveryTask::start(|_, _| Err("synthetic failure".into()));
        assert_eq!(
            wait_for_completion(&failure),
            CatalogDiscoveryEvent::Completed(Err("synthetic failure".into()))
        );

        let panic = CatalogDiscoveryTask::start(|_, _| -> Result<CatalogDiscoveryReport, String> {
            panic!("synthetic worker panic detail")
        });
        assert_eq!(
            wait_for_completion(&panic),
            CatalogDiscoveryEvent::Completed(Err(
                "catalog discovery worker panicked: synthetic worker panic detail".into()
            ))
        );
    }

    #[test]
    fn catalog_task_propagates_cancel_and_drop_joins_worker() {
        let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_stopped = stopped.clone();
        let task = CatalogDiscoveryTask::start(move |cancellation, sender| {
            sender
                .send(CatalogDiscoveryEvent::Progress(
                    CatalogDiscoveryPhase::FetchingCatalog,
                ))
                .unwrap();
            while !cancellation.is_cancelled() {
                thread::sleep(Duration::from_millis(2));
            }
            worker_stopped.store(true, std::sync::atomic::Ordering::Release);
            Err(SourceError::Cancelled.to_string())
        });
        assert_eq!(
            wait_for_event(&task),
            CatalogDiscoveryEvent::Progress(CatalogDiscoveryPhase::FetchingCatalog)
        );
        task.cancel();
        assert_eq!(
            wait_for_completion(&task),
            CatalogDiscoveryEvent::Completed(Err(SourceError::Cancelled.to_string()))
        );
        drop(task);
        assert!(stopped.load(std::sync::atomic::Ordering::Acquire));
    }

    #[test]
    fn cancelled_discovery_stops_before_registry_or_network_access() {
        let root = std::env::temp_dir().join(format!(
            "specweave-catalog-cancel-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let cancellation = CancellationToken::default();
        cancellation.cancel();
        let error = discover_catalog_with_cancellation(
            &root,
            "synthetic",
            &[],
            &AcquisitionPolicy::default(),
            &cancellation,
            |_| panic!("cancelled discovery must not report progress"),
        )
        .unwrap_err();
        assert_eq!(error, SourceError::Cancelled);
        assert!(!root.exists());
    }

    fn catalog() -> CatalogDefinition {
        CatalogDefinition {
            id: "sample".into(),
            producer: "Example Org".into(),
            category: "CPU".into(),
            architecture: Some("x86-64".into()),
            device_family: None,
            workspace_id: None,
            catalog_url: "https://docs.example.org/catalog".into(),
            allowed_domains: vec!["example.org".into()],
            connector: CatalogConnector::HtmlAnchors,
            access_note: None,
            enabled: true,
        }
    }

    #[test]
    fn default_vendor_catalogs_use_official_documentation_indexes() {
        let catalogs = default_catalogs();
        let by_id = |id| catalogs.iter().find(|catalog| catalog.id == id).unwrap();
        let intel = by_id("intel-cpu");
        assert!(intel.catalog_url.contains("intel-sdm.html"));
        let amd = by_id("amd-cpu");
        assert!(
            amd.catalog_url
                .ends_with("/browse-by-resource-type/documentation.html")
        );
        let nvidia = by_id("nvidia-gpu");
        assert!(
            nvidia
                .catalog_url
                .starts_with("https://docs.nvidia.com/cuda/")
        );
        assert!(
            nvidia
                .allowed_domains
                .iter()
                .any(|domain| domain == "docs.nvidia.com")
        );
        let radeon = by_id("radeon-gpu");
        assert!(
            radeon
                .catalog_url
                .ends_with("/amd-gpu-architecture-programming-documentation/")
        );
    }

    fn doc(title: &str, path: &str) -> DocumentMetadata {
        DocumentMetadata {
            id: "doc1".into(),
            path: path.into(),
            name: title.into(),
            format: Some("pdf".into()),
            size_bytes: None,
            sha256: Some("a".repeat(64)),
            source_type: None,
            title: title.into(),
            producer: "Example Org".into(),
            publication_id: None,
            revision: None,
            published: None,
            architecture: None,
            family: None,
            doc_type: None,
            license: None,
            restrictions: None,
            status: None,
            metadata_json: None,
        }
    }

    #[test]
    fn parses_official_link_and_marks_unknown_revision_unverified() {
        let html = r#"<a href="/manual.pdf">Example Architecture Manual</a><a href="https://evil.invalid/specification.pdf">External Specification</a>"#;
        let results = parse_html_catalog(
            &catalog(),
            html,
            &[doc("Example Architecture Manual", "local/manual.pdf")],
            7,
        )
        .unwrap();
        assert_eq!(results.len(), 1);
        assert_eq!(results[0].status, CatalogMatchStatus::Unverified);
        assert_eq!(results[0].revision, None);
        assert_eq!(results[0].local_paths, vec!["local/manual.pdf"]);
    }

    #[test]
    fn html_data_attributes_are_recorded_as_source_attested_and_compared_by_id() {
        let html = r#"<a href="/release" data-document-id="DOC-42" data-revision="3.2" data-publication-date="2026-03-01" data-download-url="/release/spec.xml">Acme CPU Architecture Specification</a>"#;
        let mut local = doc("Other local filename", "library/other.xml");
        local.publication_id = Some("DOC-42".into());
        local.revision = Some("3.2".into());
        let candidates = parse_html_catalog(&catalog(), html, &[local], 11).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].status, CatalogMatchStatus::UpToDate);
        assert_eq!(candidates[0].document_id.as_deref(), Some("DOC-42"));
        assert_eq!(candidates[0].revision.as_deref(), Some("3.2"));
        assert_eq!(
            candidates[0].publication_date.as_deref(),
            Some("2026-03-01")
        );
        assert_eq!(
            candidates[0].download_url.as_deref(),
            Some("https://docs.example.org/release/spec.xml")
        );
        assert_eq!(
            candidates[0].metadata_provenance["revision"],
            MetadataProvenance::SourceAttested
        );
        assert_eq!(
            candidates[0].metadata_provenance["download_url"],
            MetadataProvenance::SourceAttested
        );
    }

    #[test]
    fn generic_and_administrative_catalog_links_are_never_reported_missing() {
        let html = r#"
            <a href="/documentation">Documentation</a>
            <a href="/governance">Governance Documents</a>
            <a href="/tax">UK Tax Strategy</a>
            <a href="/privacy">Cookie Policy</a>
            <a href="/product-stack">Enterprise AI Reference Stack</a>
            <a href="/manual.pdf?utm_source=portal#page=1">x86 Architecture Specification</a>
            <a href="/manual.pdf?utm_medium=web">x86 Architecture Specification</a>
        "#;
        let candidates = parse_html_catalog(&catalog(), html, &[], 10).unwrap();
        assert_eq!(
            candidates.len(),
            6,
            "canonical URL removes tracking and fragment variants"
        );
        let missing = candidates
            .iter()
            .filter(|candidate| candidate.status == CatalogMatchStatus::Missing)
            .collect::<Vec<_>>();
        assert_eq!(missing.len(), 1);
        assert_eq!(
            missing[0].classification,
            CandidateClassification::TechnicalDocument
        );
        for candidate in candidates.iter().filter(|candidate| {
            candidate.classification != CandidateClassification::TechnicalDocument
        }) {
            assert_ne!(candidate.status, CatalogMatchStatus::Missing);
        }
        assert!(
            candidates.iter().any(|candidate| candidate.classification
                == CandidateClassification::AdministrativeDocument)
        );
        assert!(
            candidates.iter().any(
                |candidate| candidate.classification == CandidateClassification::IrrelevantPage
            )
        );
        assert!(
            candidates.iter().any(|candidate| candidate.classification
                == CandidateClassification::PromotionalMaterial)
        );
    }

    #[test]
    fn json_feed_without_identity_or_direct_artifact_is_not_declared_missing() {
        let mut feed_catalog = catalog();
        feed_catalog.connector = CatalogConnector::JsonFeed;
        let feed = r#"[{"title":"Documentation","url":"https://docs.example.org/documentation"}]"#;
        let candidates = parse_json_catalog(&feed_catalog, feed, &[], 10).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].status, CatalogMatchStatus::Unverified);
        assert_eq!(candidates[0].revision, None);
    }

    #[test]
    fn catalog_and_source_registries_use_independent_persisted_files() {
        let root = std::env::temp_dir().join(format!(
            "specweave-separated-registry-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let catalog_path = root.join("official-catalogs.json");
        let source_path = root.join("official-sources.json");
        let mut catalogs = CatalogRegistry::open(&catalog_path).unwrap();
        catalogs
            .record_discovery(
                CatalogDiscoveryReport {
                    catalog_id: "amd-cpu".into(),
                    status: CatalogMatchStatus::Unverified,
                    checked_at_unix: 1,
                    candidates: 0,
                    detail: "fixture".into(),
                },
                Vec::new(),
            )
            .unwrap();
        let candidate = parse_html_catalog(
            &catalog(),
            r#"<a href="/manual.pdf">Architecture Specification</a>"#,
            &[],
            2,
        )
        .unwrap()
        .remove(0);
        crate::StudioApplication::register_discovered_candidate(
            &source_path,
            &candidate,
            crate::SourceScope::Library,
        )
        .unwrap();
        crate::StudioApplication::register_discovered_candidate(
            &source_path,
            &candidate,
            crate::SourceScope::Library,
        )
        .unwrap();
        assert_eq!(
            CatalogRegistry::open(catalog_path).unwrap().reports().len(),
            1
        );
        assert_eq!(
            crate::OfficialSourceRegistry::open(source_path)
                .unwrap()
                .records()
                .len(),
            1
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn registering_a_discovered_revision_preserves_only_source_attested_metadata() {
        let root =
            std::env::temp_dir().join(format!("specweave-source-evidence-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let mut feed_catalog = catalog();
        feed_catalog.connector = CatalogConnector::JsonFeed;
        let feed = r#"[{"title":"Example CPU Programming Guide","url":"https://docs.example.org/guide","download_url":"https://docs.example.org/guide.pdf","document_id":"DOC-9","revision":"2.4","publication_date":"2026-03-01"}]"#;
        let candidate = parse_json_catalog(&feed_catalog, feed, &[], 10)
            .unwrap()
            .remove(0);
        let path = root.join("sources.json");
        crate::StudioApplication::register_discovered_candidate(
            &path,
            &candidate,
            crate::SourceScope::Library,
        )
        .unwrap();
        let source = crate::OfficialSourceRegistry::open(path)
            .unwrap()
            .records()
            .first()
            .unwrap()
            .clone();
        assert_eq!(source.document_id.as_deref(), Some("DOC-9"));
        assert_eq!(source.revision.as_deref(), Some("2.4"));
        assert_eq!(
            source.metadata_provenance.get("revision"),
            Some(&MetadataProvenance::SourceAttested)
        );
        assert_eq!(
            source.metadata_provenance.get("producer"),
            Some(&MetadataProvenance::MaintainerEntered)
        );
        assert!(
            source
                .evidence
                .iter()
                .any(|evidence| evidence.field == "revision" && evidence.value == "2.4")
        );
        assert_eq!(source.authenticity_status, crate::SourceStatus::Unverified);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn classification_preserves_missing_duplicate_and_update_states() {
        assert_eq!(CatalogMatchStatus::Missing.as_str(), "MISSING");
        assert_eq!(CatalogMatchStatus::Duplicate.as_str(), "DUPLICATE");
        assert_eq!(
            CatalogMatchStatus::UpdateAvailable.as_str(),
            "UPDATE_AVAILABLE"
        );
        assert_eq!(CatalogMatchStatus::UpToDate.as_str(), "UP_TO_DATE");
        assert_eq!(
            CatalogMatchStatus::RestrictedAccess.as_str(),
            "RESTRICTED_ACCESS"
        );
        assert_eq!(
            CatalogMatchStatus::SourceUnreachable.as_str(),
            "SOURCE_UNREACHABLE"
        );
    }

    #[test]
    fn json_feed_uses_explicit_revision_metadata_for_update_comparison() {
        let mut feed_catalog = catalog();
        feed_catalog.connector = CatalogConnector::JsonFeed;
        let local = doc("Architecture Reference", "manual.pdf");
        let mut local = local;
        local.publication_id = Some("DOC-7".into());
        local.revision = Some("1.9".into());
        let feed = r#"[{"title":"Architecture Reference","url":"https://docs.example.org/doc","download_url":"https://docs.example.org/rev2.pdf","document_id":"DOC-7","revision":"2.0","publication_date":"2026-01-02"}]"#;
        let candidates = parse_json_catalog(&feed_catalog, feed, &[local], 8).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].status, CatalogMatchStatus::UpdateAvailable);
        assert_eq!(candidates[0].revision.as_deref(), Some("2.0"));
        assert_eq!(
            candidates[0].download_url.as_deref(),
            Some("https://docs.example.org/rev2.pdf")
        );
    }

    #[test]
    fn same_document_id_keeps_distinct_revisions_but_merges_alternate_urls() {
        let mut feed_catalog = catalog();
        feed_catalog.connector = CatalogConnector::JsonFeed;
        let feed = r#"[
            {"title":"Intel SDM Volume 3A","url":"https://docs.example.org/sdm-093","download_url":"https://docs.example.org/sdm-093.pdf","document_id":"SDM-3A","revision":"093"},
            {"title":"Intel SDM Volume 3A","url":"https://docs.example.org/sdm-093-mirror","download_url":"https://docs.example.org/mirror/sdm-093.pdf","document_id":"SDM-3A","revision":"093"},
            {"title":"Intel SDM Volume 3A","url":"https://docs.example.org/sdm-092","download_url":"https://docs.example.org/sdm-092.pdf","document_id":"SDM-3A","revision":"092"}
        ]"#;
        let candidates = parse_json_catalog(&feed_catalog, feed, &[], 10).unwrap();
        assert_eq!(candidates.len(), 2);
        assert_eq!(candidates[0].alternate_urls.len(), 2);
        let groups = group_logical_documents(&candidates, Some("sample"));
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].current_revision.as_deref(), Some("093"));
        assert_eq!(groups[0].revisions.len(), 2);
        assert!(group_logical_documents(&candidates, Some("nvidia")).is_empty());
    }

    #[test]
    fn grouping_uses_producer_and_document_id_when_logical_id_is_absent() {
        let candidate =
            |id: &str, producer: &str, document_id: &str, revision: &str| CatalogCandidate {
                id: id.into(),
                catalog_id: "sample".into(),
                producer: producer.into(),
                category: "CPU manuals".into(),
                architecture: Some("x86-64".into()),
                device_family: Some("Example 9".into()),
                title: "Example processor reference".into(),
                classification: CandidateClassification::TechnicalDocument,
                metadata_provenance: BTreeMap::new(),
                resource_kind: CandidateResourceKind::DownloadableFile,
                logical_document_id: None,
                alternate_urls: vec![format!("https://docs.example.org/{id}")],
                excluded: false,
                publication_url: format!("https://docs.example.org/{id}"),
                download_url: Some(format!("https://docs.example.org/{id}.pdf")),
                document_id: Some(document_id.into()),
                revision: Some(revision.into()),
                publication_date: None,
                metadata_evidence_url: "https://docs.example.org/catalog".into(),
                last_seen_unix: 1,
                status: CatalogMatchStatus::Unverified,
                local_paths: Vec::new(),
                detail: String::new(),
            };
        let groups = group_logical_documents(
            &[
                candidate("rev-9", "Example Org", "DOC-7", "9"),
                candidate("rev-10", "example org", "doc-7", "10"),
                candidate("other", "Other Org", "DOC-7", "10"),
                candidate("missing-producer", "", "DOC-7", "10"),
            ],
            None,
        );
        assert_eq!(groups.len(), 3);
        let example = groups
            .iter()
            .find(|group| group.producer == "Example Org")
            .unwrap();
        assert_eq!(example.revisions.len(), 2);
        assert_eq!(example.current_revision.as_deref(), Some("10"));
        assert_eq!(example.revision_ordering, RevisionOrdering::Ordered);
    }

    #[test]
    fn numeric_revision_order_is_stable_and_unknown_revisions_block_latest_choice() {
        assert_eq!(
            compare_numeric_revision("v1.0.0", "1"),
            Some(std::cmp::Ordering::Equal)
        );
        let candidate = |id: &str, revision: Option<&str>| CatalogCandidate {
            id: id.into(),
            catalog_id: "sample".into(),
            producer: "Example Org".into(),
            category: "CPU manuals".into(),
            architecture: None,
            device_family: None,
            title: "Example processor reference".into(),
            classification: CandidateClassification::TechnicalDocument,
            metadata_provenance: BTreeMap::new(),
            resource_kind: CandidateResourceKind::DownloadableFile,
            logical_document_id: Some("doc-7".into()),
            alternate_urls: Vec::new(),
            excluded: false,
            publication_url: format!("https://docs.example.org/{id}"),
            download_url: None,
            document_id: Some("DOC-7".into()),
            revision: revision.map(str::to_owned),
            publication_date: None,
            metadata_evidence_url: "https://docs.example.org/catalog".into(),
            last_seen_unix: 1,
            status: CatalogMatchStatus::Unverified,
            local_paths: Vec::new(),
            detail: String::new(),
        };
        let group = group_logical_documents(
            &[candidate("rev-1", Some("1")), candidate("unknown", None)],
            None,
        )
        .remove(0);
        assert_eq!(group.current_revision, None);
        assert_eq!(group.revision_ordering, RevisionOrdering::Ambiguous);
    }

    #[test]
    fn normalized_metadata_identity_keeps_category_and_title_distinctions() {
        let first = normalized_metadata_identity(
            "Example Org",
            "CPU manuals",
            Some("x86-64"),
            Some("Example 9"),
            "Example Processor Reference",
        )
        .unwrap();
        let same = normalized_metadata_identity(
            "example org",
            "CPU manuals",
            Some("x86-64"),
            Some("Example 9"),
            " example   processor reference ",
        )
        .unwrap();
        let distinct = normalized_metadata_identity(
            "Example Org",
            "Chipset manuals",
            Some("x86-64"),
            Some("Example 9"),
            "Example Processor Reference",
        )
        .unwrap();
        assert_eq!(first, same);
        assert_ne!(first, distinct);
        assert!(normalized_metadata_identity("", "", None, None, "Short").is_none());
    }

    #[test]
    fn revision_ordering_does_not_invent_order_for_non_numeric_revisions() {
        let mut feed_catalog = catalog();
        feed_catalog.connector = CatalogConnector::JsonFeed;
        let feed = r#"[
            {"title":"Example Architecture Specification","url":"https://docs.example.org/a","document_id":"SPEC-1","revision":"Rev A"},
            {"title":"Example Architecture Specification","url":"https://docs.example.org/b","document_id":"SPEC-1","revision":"Final"}
        ]"#;
        let candidates = parse_json_catalog(&feed_catalog, feed, &[], 10).unwrap();
        let groups = group_logical_documents(&candidates, None);
        assert_eq!(groups[0].revision_ordering, RevisionOrdering::Ambiguous);
        assert_eq!(groups[0].current_revision, None);
    }

    #[test]
    fn administrative_and_navigation_candidates_are_not_downloadable() {
        assert_eq!(
            candidate_resource_kind(CandidateClassification::IrrelevantPage, None),
            CandidateResourceKind::Irrelevant
        );
        assert_eq!(
            candidate_resource_kind(CandidateClassification::PublicationPage, None),
            CandidateResourceKind::HtmlDocumentation
        );
        assert_eq!(
            candidate_resource_kind(CandidateClassification::NavigationPage, None),
            CandidateResourceKind::NavigationLink
        );
    }

    #[test]
    fn catalog_registry_seeds_official_catalogs_and_persists_custom_catalogs() {
        let temp = std::env::temp_dir().join(format!("specweave-catalog-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        let path = temp.join("catalogs.json");
        let mut registry = CatalogRegistry::open(&path).unwrap();
        assert!(
            registry
                .catalogs()
                .iter()
                .any(|entry| entry.id == "pci-sig" && entry.access_note.is_some())
        );
        registry.add_catalog(catalog()).unwrap();
        let reopened = CatalogRegistry::open(path).unwrap();
        assert!(reopened.catalogs().iter().any(|entry| entry.id == "sample"));
        let _ = fs::remove_dir_all(temp);
    }

    #[test]
    fn catalog_schema_migration_is_repeatable_and_preserves_reports() {
        let root =
            std::env::temp_dir().join(format!("specweave-catalog-v1-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("catalogs.json");
        let legacy = serde_json::json!({"schema_version":1,"catalogs":[],"candidates":[],"reports":[{"catalog_id":"amd-cpu","status":"UNVERIFIED","checked_at_unix":7,"candidates":0,"detail":"synthetic report"}]});
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let registry = CatalogRegistry::open(&path).unwrap();
        assert_eq!(registry.reports()[0].detail, "synthetic report");
        assert_eq!(registry.data.schema_version, 3);
        let migrated: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(migrated["schema_version"], 3);
        assert_eq!(migrated["reports"][0]["detail"], "synthetic report");
        assert!(fs::read_dir(&root).unwrap().any(|entry| {
            entry
                .unwrap()
                .path()
                .extension()
                .is_some_and(|ext| ext == "bak")
        }));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn source_registry_json_is_rejected_as_catalog_registry_with_path() {
        let root =
            std::env::temp_dir().join(format!("specweave-catalog-kind-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("sources.json");
        let bytes =
            br#"{"schema_version":3,"sources":[],"revisions":[],"activities":[],"categories":[]}"#;
        fs::write(&path, bytes).unwrap();
        let error = CatalogRegistry::open(&path).unwrap_err().to_string();
        assert!(error.contains(&path.display().to_string()));
        assert!(error.contains("catalogs"));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let _ = fs::remove_dir_all(root);
    }
}
