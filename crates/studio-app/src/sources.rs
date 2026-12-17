use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub(crate) mod acquisition;
pub use acquisition::{
    AcquisitionEvent, AcquisitionPhase, AcquisitionPolicy, AcquisitionProgress, AcquisitionReport,
    AcquisitionTask, SourceRevision, SourceVerification, start_source_acquisition,
    start_source_acquisition_batch, start_source_monitor, start_source_revision_reindex,
    start_source_verification, start_source_verification_batch,
};

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SourceScope {
    Library,
    Workspace,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum SourceResourceKind {
    DownloadableDocument,
    HtmlDocumentation,
    Portal,
    Irrelevant,
    #[default]
    Unverified,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SourceStatus {
    Unverified,
    Verified,
    Outdated,
    Partial,
    Invalid,
    Unsupported,
    Missing,
    Unreachable,
    RestrictedAccess,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum MetadataProvenance {
    SourceAttested,
    MaintainerEntered,
    Inferred,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceEvidence {
    pub field: String,
    pub value: String,
    pub provenance: MetadataProvenance,
    pub evidence_url: Option<String>,
    pub verified_at_unix: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct OfficialSource {
    pub id: String,
    pub producer: String,
    #[serde(default)]
    pub document_title: Option<String>,
    #[serde(default)]
    pub resource_kind: SourceResourceKind,
    #[serde(default)]
    pub quarantined: bool,
    pub category: String,
    pub architecture: String,
    #[serde(default)]
    pub device_family: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub expected_format: Option<String>,
    #[serde(default)]
    pub expected_sha256: Option<String>,
    #[serde(default)]
    pub metadata_provenance: BTreeMap<String, MetadataProvenance>,
    #[serde(default)]
    pub evidence: Vec<SourceEvidence>,
    pub publication_url: String,
    pub download_url: Option<String>,
    pub document_id: Option<String>,
    pub revision: Option<String>,
    pub publication_date: Option<String>,
    pub sha256: Option<String>,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub last_checked_unix: Option<u64>,
    pub license: Option<String>,
    pub restrictions: Option<String>,
    #[serde(default)]
    pub auto_update_authorized: bool,
    pub authenticity_status: SourceStatus,
    pub update_status: SourceStatus,
    pub scope: SourceScope,
    pub last_error: Option<String>,
}

/// A read-only view over registered source records that describe one logical publication.
/// Source IDs stay attached to every record so callers can target actions at one URL/revision.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RegisteredDocumentGroup {
    pub identity: String,
    pub title: String,
    pub producer: String,
    pub category: String,
    pub architecture: Option<String>,
    pub device_family: Option<String>,
    pub sources: Vec<OfficialSource>,
    pub revisions: Vec<SourceRevision>,
    pub alternate_urls: Vec<String>,
    pub remote_revision: Option<String>,
    pub remote_revision_verified: bool,
    pub revision_ordering: crate::RevisionOrdering,
}

/// Groups registry entries without changing the persisted schema or discarding their IDs.
/// Revision strings are never part of a document's logical identity.
pub fn group_registered_sources(
    sources: &[OfficialSource],
    revisions: &[SourceRevision],
) -> Vec<RegisteredDocumentGroup> {
    let mut revisions_by_source = std::collections::HashMap::<&str, Vec<&SourceRevision>>::new();
    for revision in revisions {
        revisions_by_source
            .entry(revision.source_id.as_str())
            .or_default()
            .push(revision);
    }
    let mut groups = BTreeMap::<String, Vec<OfficialSource>>::new();
    for source in sources {
        let identity = if let (Some(producer), Some(document_id)) = (
            (!source.producer.trim().is_empty())
                .then(|| source.producer.trim().to_ascii_lowercase()),
            source
                .document_id
                .as_deref()
                .map(str::trim)
                .filter(|value| !value.is_empty()),
        ) {
            format!(
                "publication:{}|{}",
                producer,
                document_id.to_ascii_lowercase()
            )
        } else {
            crate::catalog::normalized_metadata_identity(
                &source.producer,
                &source.category,
                Some(&source.architecture),
                source.device_family.as_deref(),
                source.document_title.as_deref().unwrap_or_default(),
            )
            .unwrap_or_else(|| format!("source:{}", source.id))
        };
        groups.entry(identity).or_default().push(source.clone());
    }

    let mut output = groups
        .into_iter()
        .map(|(identity, mut sources)| {
            sources.sort_by(|left, right| left.id.cmp(&right.id));
            let source_ids = sources
                .iter()
                .map(|source| source.id.as_str())
                .collect::<std::collections::BTreeSet<_>>();
            let mut retained_revisions = source_ids
                .iter()
                .filter_map(|source_id| revisions_by_source.get(source_id))
                .flat_map(|source_revisions| source_revisions.iter().copied())
                .cloned()
                .collect::<Vec<_>>();
            retained_revisions.sort_by(|left, right| {
                left.source_id.cmp(&right.source_id).then_with(|| {
                    match (left.revision.as_deref(), right.revision.as_deref()) {
                        (Some(left_revision), Some(right_revision)) => {
                            crate::catalog::compare_numeric_revision(right_revision, left_revision)
                                .unwrap_or_else(|| left_revision.cmp(right_revision))
                                .then_with(|| left_revision.cmp(right_revision))
                        }
                        _ => right.downloaded_at_unix.cmp(&left.downloaded_at_unix),
                    }
                })
            });
            let mut alternate_urls = sources
                .iter()
                .flat_map(|source| {
                    std::iter::once(source.publication_url.clone())
                        .chain(source.download_url.clone())
                })
                .collect::<Vec<_>>();
            alternate_urls.sort();
            alternate_urls.dedup();

            let has_unknown_revision = sources.iter().any(|source| {
                source
                    .revision
                    .as_deref()
                    .or(source.version.as_deref())
                    .is_none_or(|value| value.trim().is_empty())
            });
            let distinct_revisions = sources
                .iter()
                .filter_map(|source| source.revision.as_deref().or(source.version.as_deref()))
                .filter(|value| !value.trim().is_empty())
                .collect::<std::collections::BTreeSet<_>>();
            let all_numeric = distinct_revisions.iter().all(|revision| {
                crate::catalog::compare_numeric_revision(revision, revision).is_some()
            });
            let revision_ordering = if distinct_revisions.is_empty() {
                crate::RevisionOrdering::Unknown
            } else if has_unknown_revision {
                crate::RevisionOrdering::Ambiguous
            } else if all_numeric || distinct_revisions.len() == 1 {
                crate::RevisionOrdering::Ordered
            } else {
                crate::RevisionOrdering::Ambiguous
            };
            let remote_revision = if revision_ordering == crate::RevisionOrdering::Ordered {
                sources
                    .iter()
                    .filter_map(|source| source.revision.as_deref().or(source.version.as_deref()))
                    .max_by(|left, right| {
                        crate::catalog::compare_numeric_revision(left, right)
                            .unwrap_or_else(|| left.cmp(right))
                            .then_with(|| left.cmp(right))
                    })
                    .map(str::to_owned)
            } else {
                None
            };
            let remote_revision_verified =
                remote_revision.is_some()
                    && sources.iter().all(|source| {
                        source.update_status == SourceStatus::Verified
                            && source.metadata_provenance.get("revision").is_some_and(
                                |provenance| *provenance == MetadataProvenance::SourceAttested,
                            )
                    });
            let first = &sources[0];
            RegisteredDocumentGroup {
                identity,
                title: first
                    .document_title
                    .clone()
                    .unwrap_or_else(|| first.id.clone()),
                producer: first.producer.clone(),
                category: first.category.clone(),
                architecture: (!first.architecture.trim().is_empty())
                    .then(|| first.architecture.clone()),
                device_family: first.device_family.clone(),
                sources,
                revisions: retained_revisions,
                alternate_urls,
                remote_revision,
                remote_revision_verified,
                revision_ordering,
            }
        })
        .collect::<Vec<_>>();
    output.sort_by(|left, right| {
        left.category
            .cmp(&right.category)
            .then_with(|| left.producer.cmp(&right.producer))
            .then_with(|| left.title.cmp(&right.title))
    });
    output
}

/// Matches indexed local records by publication ID first and exact content hash second.
/// Titles are deliberately not used as identity evidence.
pub fn match_registered_local_documents<'a>(
    group: &RegisteredDocumentGroup,
    indexed: &'a [crate::DocumentMetadata],
) -> Vec<&'a crate::DocumentMetadata> {
    let publication_ids = group
        .sources
        .iter()
        .filter_map(|source| source.document_id.as_deref())
        .collect::<std::collections::BTreeSet<_>>();
    let hashes = group
        .revisions
        .iter()
        .map(|revision| revision.sha256.as_str())
        .chain(
            group
                .sources
                .iter()
                .filter_map(|source| source.sha256.as_deref()),
        )
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .collect::<std::collections::BTreeSet<_>>();
    let mut matches = indexed
        .iter()
        .filter(|document| {
            document
                .publication_id
                .as_deref()
                .is_some_and(|id| publication_ids.contains(id))
                || document
                    .sha256
                    .as_deref()
                    .is_some_and(|hash| hashes.contains(hash))
        })
        .collect::<Vec<_>>();
    matches.sort_by(|left, right| left.path.cmp(&right.path));
    matches.dedup_by(|left, right| left.path == right.path);
    matches
}

/// Matches local indexed documents for all logical groups using shared publication-ID and hash
/// indexes, avoiding a full local-document scan for every group in the library view.
pub fn match_registered_local_documents_by_group<'a>(
    groups: &[RegisteredDocumentGroup],
    indexed: &'a [crate::DocumentMetadata],
) -> BTreeMap<String, Vec<&'a crate::DocumentMetadata>> {
    let mut by_publication_id = std::collections::HashMap::<&str, Vec<usize>>::new();
    let mut by_hash = std::collections::HashMap::<&str, Vec<usize>>::new();
    for (index, document) in indexed.iter().enumerate() {
        if let Some(publication_id) = document.publication_id.as_deref() {
            by_publication_id
                .entry(publication_id)
                .or_default()
                .push(index);
        }
        if let Some(hash) = document.sha256.as_deref() {
            by_hash.entry(hash).or_default().push(index);
        }
    }

    groups
        .iter()
        .map(|group| {
            let mut matching_indices = std::collections::BTreeSet::new();
            for source in &group.sources {
                if let Some(publication_id) = source.document_id.as_deref()
                    && let Some(documents) = by_publication_id.get(publication_id)
                {
                    matching_indices.extend(documents.iter().copied());
                }
            }
            for hash in group
                .revisions
                .iter()
                .map(|revision| revision.sha256.as_str())
                .chain(
                    group
                        .sources
                        .iter()
                        .filter_map(|source| source.sha256.as_deref()),
                )
                .filter(|hash| {
                    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
            {
                if let Some(documents) = by_hash.get(hash) {
                    matching_indices.extend(documents.iter().copied());
                }
            }
            let mut matches = matching_indices
                .into_iter()
                .map(|index| &indexed[index])
                .collect::<Vec<_>>();
            matches.sort_by(|left, right| left.path.cmp(&right.path));
            matches.dedup_by(|left, right| left.path == right.path);
            (group.identity.clone(), matches)
        })
        .collect()
}

impl OfficialSource {
    pub fn can_download(&self) -> bool {
        !self.quarantined
            && self.resource_kind == SourceResourceKind::DownloadableDocument
            && self
                .download_url
                .as_deref()
                .is_some_and(|url| validate_https_url(url).is_ok())
    }

    pub fn auto_update_eligible(&self) -> bool {
        self.can_download()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StagedCandidate {
    pub source_id: String,
    pub staged_path: PathBuf,
    pub size_bytes: u64,
    pub sha256: String,
    pub format: String,
    pub integrity: SourceStatus,
    pub authenticity: SourceStatus,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceActivity {
    pub source_id: String,
    pub event: String,
    pub status: SourceStatus,
    pub detail: String,
    pub timestamp_unix: u64,
}

/// A single parsed view of the source registry, shared by library and activity screens.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SourceRegistrySnapshot {
    pub sources: Vec<OfficialSource>,
    pub groups: Vec<RegisteredDocumentGroup>,
    pub activities: Vec<SourceActivity>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    Io(String),
    InvalidUrl,
    DuplicateId,
    SourceNotFound,
    TooLarge(u64),
    UnsupportedFormat,
    InvalidUtf8,
    NetworkUnsupported,
    Cancelled,
    Network(String),
    UnsafeAddress,
    RedirectLimit,
    InvalidResponse(String),
}
impl std::fmt::Display for SourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "source registry I/O error: {e}"),
            Self::InvalidUrl => write!(f, "official source must use a valid HTTPS URL"),
            Self::DuplicateId => write!(f, "source ID already exists"),
            Self::SourceNotFound => write!(f, "source ID was not found"),
            Self::TooLarge(limit) => {
                write!(f, "candidate exceeds configured limit of {limit} bytes")
            }
            Self::UnsupportedFormat => {
                write!(f, "candidate format or signature is unsupported or invalid")
            }
            Self::InvalidUtf8 => write!(f, "text candidate is not valid UTF-8"),
            Self::NetworkUnsupported => write!(
                f,
                "HTTPS checks and downloads are unavailable: no HTTP/TLS client is present in the locked vendored dependencies"
            ),
            Self::Cancelled => write!(
                f,
                "source operation cancelled; resumable staging data preserved when possible"
            ),
            Self::Network(error) => write!(f, "HTTPS source operation failed: {error}"),
            Self::UnsafeAddress => write!(
                f,
                "source URL resolves to a local, private, or reserved address"
            ),
            Self::RedirectLimit => write!(f, "source exceeded the configured redirect limit"),
            Self::InvalidResponse(error) => write!(f, "invalid source response: {error}"),
        }
    }
}
impl std::error::Error for SourceError {}
impl From<std::io::Error> for SourceError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.to_string())
    }
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct RegistryData {
    schema_version: u32,
    sources: Vec<OfficialSource>,
    #[serde(default)]
    revisions: Vec<SourceRevision>,
    #[serde(default)]
    activities: Vec<SourceActivity>,
    #[serde(default)]
    categories: Vec<CustomCategory>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CustomCategory {
    pub id: String,
    pub label: String,
    pub parent_id: Option<String>,
}

#[derive(Debug)]
pub struct OfficialSourceRegistry {
    path: PathBuf,
    data: RegistryData,
    baseline_hash: Option<String>,
    original_json: Option<serde_json::Value>,
}

impl OfficialSourceRegistry {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, SourceError> {
        let path = path.into();
        let (mut data, baseline_hash, original_json) = match read_persisted_json(&path) {
            Ok(Some((bytes, digest))) => {
                let root: serde_json::Value = serde_json::from_slice(&bytes).map_err(|error| {
                    registry_error(&path, format!("invalid source registry JSON: {error}"))
                })?;
                if !root.get("sources").is_some_and(serde_json::Value::is_array) {
                    return Err(registry_error(
                        &path,
                        "expected source registry schema containing a `sources` array; file was preserved",
                    ));
                }
                let data = serde_json::from_slice(&bytes).map_err(|error| {
                    registry_error(&path, format!("invalid source registry schema: {error}"))
                })?;
                (data, Some(digest), Some(root))
            }
            Ok(None) => (
                RegistryData {
                    schema_version: 4,
                    sources: vec![],
                    revisions: vec![],
                    activities: vec![],
                    categories: vec![],
                },
                None,
                None,
            ),
            Err(error) => {
                return Err(registry_error(
                    &path,
                    format!("cannot read registry: {error}"),
                ));
            }
        };
        if (1..=4).contains(&data.schema_version) {
            if data.schema_version < 4 {
                for source in &mut data.sources {
                    source.auto_update_authorized = false;
                    let classification = crate::catalog::classify_candidate(
                        source.document_title.as_deref().unwrap_or(&source.id),
                        source
                            .download_url
                            .as_deref()
                            .unwrap_or(&source.publication_url),
                    );
                    source.resource_kind = match crate::catalog::candidate_resource_kind(
                        classification,
                        source.download_url.as_deref(),
                    ) {
                        crate::catalog::CandidateResourceKind::DownloadableFile => {
                            SourceResourceKind::DownloadableDocument
                        }
                        crate::catalog::CandidateResourceKind::HtmlDocumentation => {
                            SourceResourceKind::HtmlDocumentation
                        }
                        crate::catalog::CandidateResourceKind::PortalIndex => {
                            SourceResourceKind::Portal
                        }
                        crate::catalog::CandidateResourceKind::Irrelevant => {
                            SourceResourceKind::Irrelevant
                        }
                        _ => SourceResourceKind::Unverified,
                    };
                    if source.resource_kind == SourceResourceKind::Irrelevant {
                        source.quarantined = true;
                    }
                }
            }
            data.schema_version = 4;
        } else {
            return Err(SourceError::Io(format!(
                "{}: unsupported source registry schema {}",
                path.display(),
                data.schema_version
            )));
        }
        let mut registry = Self {
            path,
            data,
            baseline_hash,
            original_json,
        };
        if registry.baseline_hash.is_some() && registry.data.schema_version == 4 {
            // Older records are rewritten only after schema validation and retained backup.
            let original_version = read_registry_version(&registry.path)?;
            if original_version < 4 {
                registry.save()?;
            }
        }
        Ok(registry)
    }

    pub fn records(&self) -> &[OfficialSource] {
        &self.data.sources
    }

    pub fn revisions(&self) -> &[SourceRevision] {
        &self.data.revisions
    }

    pub fn activities(&self) -> &[SourceActivity] {
        &self.data.activities
    }

    pub fn categories(&self) -> &[CustomCategory] {
        &self.data.categories
    }

    pub fn register(&mut self, source: OfficialSource) -> Result<(), SourceError> {
        if source.id.trim().is_empty() || source.producer.trim().is_empty() {
            return Err(SourceError::InvalidUrl);
        }
        validate_https_url(&source.publication_url)?;
        if let Some(url) = source.download_url.as_deref() {
            validate_https_url(url)?;
        }
        if let Some(expected_hash) = source.expected_sha256.as_deref() {
            validate_sha256(expected_hash)?;
        }
        if source.auto_update_authorized && !source.auto_update_eligible() {
            return Err(SourceError::InvalidResponse(
                "scheduled updates require a non-quarantined downloadable document with a direct URL".into(),
            ));
        }
        if self
            .data
            .sources
            .iter()
            .any(|existing| existing.id == source.id)
        {
            return Err(SourceError::DuplicateId);
        }
        self.data.sources.push(source);
        self.data.sources.sort_by(|left, right| {
            left.producer
                .to_lowercase()
                .cmp(&right.producer.to_lowercase())
                .then_with(|| left.id.cmp(&right.id))
        });
        self.save()
    }

    pub fn record_activity(
        &mut self,
        source_id: &str,
        event: &str,
        status: SourceStatus,
        detail: impl Into<String>,
    ) -> Result<(), SourceError> {
        if !self
            .data
            .sources
            .iter()
            .any(|source| source.id == source_id)
        {
            return Err(SourceError::SourceNotFound);
        }
        self.data.activities.push(SourceActivity {
            source_id: source_id.into(),
            event: event.into(),
            status,
            detail: detail.into(),
            timestamp_unix: now_unix(),
        });
        if self.data.activities.len() > 10_000 {
            self.data
                .activities
                .drain(..self.data.activities.len() - 10_000);
        }
        self.save()
    }

    pub fn record_verification_failure(
        &mut self,
        source_id: &str,
        status: SourceStatus,
        detail: impl Into<String>,
    ) -> Result<(), SourceError> {
        let detail = detail.into();
        let source = self
            .data
            .sources
            .iter_mut()
            .find(|source| source.id == source_id)
            .ok_or(SourceError::SourceNotFound)?;
        source.last_checked_unix = Some(now_unix());
        source.update_status = status.clone();
        source.last_error = Some(detail.clone());
        self.data.activities.push(SourceActivity {
            source_id: source_id.into(),
            event: "manual-check-failed".into(),
            status,
            detail,
            timestamp_unix: now_unix(),
        });
        self.save()
    }

    pub fn record_revision(&mut self, revision: SourceRevision) -> Result<(), SourceError> {
        if !self
            .data
            .sources
            .iter()
            .any(|source| source.id == revision.source_id)
        {
            return Err(SourceError::SourceNotFound);
        }
        if let Some(existing) = self.data.revisions.iter_mut().find(|existing| {
            existing.source_id == revision.source_id && existing.sha256 == revision.sha256
        }) {
            existing.active = revision.active;
            existing.indexing_status = revision.indexing_status;
            existing.relative_path = revision.relative_path;
            existing.etag = revision.etag;
            existing.last_modified = revision.last_modified;
        } else {
            self.data.revisions.push(revision);
        }
        self.save()
    }

    pub fn record_revision_indexing_result(
        &mut self,
        revision_id: &str,
        status: SourceStatus,
        event: &str,
        detail: impl Into<String>,
    ) -> Result<(), SourceError> {
        let detail = detail.into();
        let revision = self
            .data
            .revisions
            .iter_mut()
            .find(|revision| revision.id == revision_id)
            .ok_or(SourceError::SourceNotFound)?;
        revision.indexing_status = status.clone();
        let source_id = revision.source_id.clone();
        self.data.activities.push(SourceActivity {
            source_id,
            event: event.into(),
            status,
            detail,
            timestamp_unix: now_unix(),
        });
        if self.data.activities.len() > 10_000 {
            self.data
                .activities
                .drain(..self.data.activities.len() - 10_000);
        }
        self.save()
    }

    pub fn add_category(&mut self, category: CustomCategory) -> Result<(), SourceError> {
        if category.id.trim().is_empty() || category.label.trim().is_empty() {
            return Err(SourceError::InvalidResponse(
                "category ID and label must be non-empty".into(),
            ));
        }
        if self
            .data
            .categories
            .iter()
            .any(|existing| existing.id == category.id)
        {
            return Err(SourceError::DuplicateId);
        }
        if category.parent_id.as_ref().is_some_and(|parent| {
            !self
                .data
                .categories
                .iter()
                .any(|existing| &existing.id == parent)
        }) {
            return Err(SourceError::InvalidResponse(
                "custom category parent does not exist".into(),
            ));
        }
        self.data.categories.push(category);
        self.data
            .categories
            .sort_by(|left, right| left.id.cmp(&right.id));
        self.save()
    }

    pub fn set_auto_update_authorized(
        &mut self,
        id: &str,
        authorized: bool,
    ) -> Result<(), SourceError> {
        let source = self
            .data
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or(SourceError::SourceNotFound)?;
        if authorized && !source.auto_update_eligible() {
            return Err(SourceError::InvalidResponse(
                "scheduled updates are not eligible: source must be a non-quarantined downloadable document with a direct URL".into(),
            ));
        }
        source.auto_update_authorized = authorized;
        self.save()
    }

    pub fn set_quarantined(&mut self, id: &str, quarantined: bool) -> Result<(), SourceError> {
        let source = self
            .data
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or(SourceError::SourceNotFound)?;
        source.quarantined = quarantined;
        if quarantined {
            source.auto_update_authorized = false;
        }
        self.data.activities.push(SourceActivity {
            source_id: id.to_owned(),
            event: if quarantined {
                "quarantine-source"
            } else {
                "restore-source"
            }
            .into(),
            status: if quarantined {
                SourceStatus::Partial
            } else {
                SourceStatus::Unverified
            },
            detail: if quarantined {
                "Source excluded from scheduled checks and acquisition; evidence retained."
            } else {
                "Source restored for maintainer review; it remains unverified."
            }
            .into(),
            timestamp_unix: now_unix(),
        });
        self.save()
    }

    pub fn set_resource_kind(
        &mut self,
        id: &str,
        resource_kind: SourceResourceKind,
    ) -> Result<(), SourceError> {
        let source = self
            .data
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or(SourceError::SourceNotFound)?;
        source.resource_kind = resource_kind;
        if !source.auto_update_eligible() {
            source.auto_update_authorized = false;
        }
        self.data.activities.push(SourceActivity {
            source_id: id.to_owned(),
            event: "classify-source".into(),
            status: SourceStatus::Unverified,
            detail: format!("Resource class set to {resource_kind:?} by maintainer; technical authenticity remains unverified."),
            timestamp_unix: now_unix(),
        });
        self.save()
    }

    /// Records a direct artifact URL selected by the maintainer from a validated catalog
    /// candidate. It never grants scheduled-update authorization.
    pub fn select_download_artifact(
        &mut self,
        id: &str,
        download_url: &str,
    ) -> Result<(), SourceError> {
        validate_https_url(download_url)?;
        let source = self
            .data
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or(SourceError::SourceNotFound)?;
        if source.quarantined {
            return Err(SourceError::InvalidResponse(
                "quarantined source cannot be updated from discovery".into(),
            ));
        }
        if source.download_url.as_deref() == Some(download_url)
            && source.resource_kind == SourceResourceKind::DownloadableDocument
        {
            return Ok(());
        }
        source.download_url = Some(download_url.to_owned());
        source.resource_kind = SourceResourceKind::DownloadableDocument;
        source.auto_update_authorized = false;
        source.update_status = SourceStatus::Unverified;
        source.last_error = Some("Maintainer selected a catalog artifact URL; the content remains unverified until downloaded and validated.".into());
        self.data.activities.push(SourceActivity {
            source_id: id.into(),
            event: "select-download-artifact".into(),
            status: SourceStatus::Unverified,
            detail:
                "Direct artifact URL selected explicitly; no scheduled authorization was granted."
                    .into(),
            timestamp_unix: now_unix(),
        });
        self.save()
    }

    /// Records that network verification was attempted but cannot be performed by this build.
    /// It deliberately does not mark the source authentic or current.
    pub fn check_network(&mut self, id: &str) -> Result<(), SourceError> {
        let source = self
            .data
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or(SourceError::SourceNotFound)?;
        source.last_checked_unix = Some(now_unix());
        source.update_status = SourceStatus::Unsupported;
        source.last_error = Some(SourceError::NetworkUnsupported.to_string());
        self.save()
    }

    /// Validates and copies a maintainer-provided local candidate to staging. This proves only
    /// byte-level consistency and format recognition, never publisher authenticity.
    pub fn stage_local_candidate(
        &mut self,
        id: &str,
        input: &Path,
        staging_root: &Path,
        max_bytes: u64,
    ) -> Result<StagedCandidate, SourceError> {
        let source = self
            .data
            .sources
            .iter()
            .find(|source| source.id == id)
            .ok_or(SourceError::SourceNotFound)?;
        if !source.can_download() {
            return Err(SourceError::InvalidResponse(
                "local acquisition requires a non-quarantined downloadable source with a direct URL".into(),
            ));
        }
        let metadata = fs::metadata(input)?;
        if !metadata.is_file() || metadata.len() > max_bytes {
            return Err(SourceError::TooLarge(max_bytes));
        }
        fs::create_dir_all(staging_root)?;
        let mut source_file = File::open(input)?;
        let name = input.file_name().ok_or(SourceError::UnsupportedFormat)?;
        let output = staging_root.join(name);
        if output.exists() {
            return Err(SourceError::Io("staging destination already exists".into()));
        }
        let temp = staging_root.join(format!(
            ".{}.stage-{}.tmp",
            name.to_string_lossy(),
            std::process::id()
        ));
        let mut destination = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        let copied = copy_hash_limited(&mut source_file, &mut destination, max_bytes);
        let (sha256, size_bytes, first) = match copied {
            Ok(result) => result,
            Err(error) => {
                drop(destination);
                let _ = fs::remove_file(&temp);
                return Err(error);
            }
        };
        if let Err(error) = destination.sync_all() {
            drop(destination);
            let _ = fs::remove_file(&temp);
            return Err(error.into());
        }
        drop(destination);
        let format = match detect_format(name, &first) {
            Ok(format) => format,
            Err(error) => {
                let _ = fs::remove_file(&temp);
                return Err(error);
            }
        };
        if let Err(error) = fs::rename(&temp, &output) {
            let _ = fs::remove_file(temp);
            return Err(error.into());
        }
        let (staged_hash, staged_size) = hash_file(&output, max_bytes)?;
        if staged_hash != sha256 || staged_size != size_bytes {
            let _ = fs::remove_file(&output);
            return Err(SourceError::Io(
                "staged candidate hash does not match streamed source hash".into(),
            ));
        }
        let source = self
            .data
            .sources
            .iter_mut()
            .find(|source| source.id == id)
            .ok_or(SourceError::SourceNotFound)?;
        source.update_status = SourceStatus::Partial;
        source.last_error = Some(
            "Local candidate staged; online publisher and current revision remain unverified."
                .into(),
        );
        self.save()?;
        Ok(StagedCandidate {
            source_id: id.into(),
            staged_path: output,
            size_bytes,
            sha256,
            format,
            integrity: SourceStatus::Verified,
            authenticity: SourceStatus::Unverified,
        })
    }

    fn save(&mut self) -> Result<(), SourceError> {
        self.data.schema_version = 4;
        let mut value =
            serde_json::to_value(&self.data).map_err(|error| SourceError::Io(error.to_string()))?;
        if let Some(original) = &self.original_json {
            preserve_unknown_json(&mut value, original);
        }
        let bytes = serde_json::to_vec_pretty(&value)
            .map_err(|error| SourceError::Io(error.to_string()))?;
        self.baseline_hash = Some(write_persisted_json(
            &self.path,
            &bytes,
            self.baseline_hash.as_deref(),
        )?);
        self.original_json = Some(value);
        Ok(())
    }
}

/// Keeps forward-compatible registry fields when typed fields are updated and serialized.
fn preserve_unknown_json(current: &mut serde_json::Value, original: &serde_json::Value) {
    match (current, original) {
        (serde_json::Value::Object(current), serde_json::Value::Object(original)) => {
            for (key, original_value) in original {
                if let Some(current_value) = current.get_mut(key) {
                    preserve_unknown_json(current_value, original_value);
                } else {
                    current.insert(key.clone(), original_value.clone());
                }
            }
        }
        (serde_json::Value::Array(current), serde_json::Value::Array(original)) => {
            let mut used = vec![false; original.len()];
            for (index, current_value) in current.iter_mut().enumerate() {
                let matched = registry_array_match(current_value, original)
                    .filter(|candidate| !used[*candidate])
                    .or_else(|| (index < original.len() && !used[index]).then_some(index));
                if let Some(matched) = matched {
                    used[matched] = true;
                    preserve_unknown_json(current_value, &original[matched]);
                }
            }
        }
        _ => {}
    }
}

fn registry_array_match(
    current: &serde_json::Value,
    original: &[serde_json::Value],
) -> Option<usize> {
    let object = current.as_object()?;
    if let Some(identity) = object.get("id").and_then(serde_json::Value::as_str) {
        return original.iter().position(|candidate| {
            candidate.get("id").and_then(serde_json::Value::as_str) == Some(identity)
        });
    }
    let source_id = object.get("source_id")?.as_str()?;
    let event = object.get("event")?.as_str()?;
    let timestamp = object.get("timestamp_unix")?;
    let status = object.get("status")?;
    let detail = object.get("detail")?;
    original.iter().position(|candidate| {
        candidate
            .get("source_id")
            .and_then(serde_json::Value::as_str)
            == Some(source_id)
            && candidate.get("event").and_then(serde_json::Value::as_str) == Some(event)
            && candidate.get("timestamp_unix") == Some(timestamp)
            && candidate.get("status") == Some(status)
            && candidate.get("detail") == Some(detail)
    })
}

pub(crate) fn registry_error(path: &Path, detail: impl std::fmt::Display) -> SourceError {
    let backups = path
        .parent()
        .and_then(|parent| fs::read_dir(parent).ok())
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().to_str().map(str::to_owned))
        .filter(|name| {
            name.starts_with(&format!(
                ".{}.",
                path.file_name().unwrap_or_default().to_string_lossy()
            )) && name.ends_with(".bak")
        })
        .collect::<Vec<_>>();
    let recovery = if backups.is_empty() {
        String::new()
    } else {
        format!("; retained backups available: {}", backups.join(", "))
    };
    SourceError::Io(format!("{}: {detail}{recovery}", path.display()))
}

fn read_registry_version(path: &Path) -> Result<u32, SourceError> {
    let (bytes, _) = read_persisted_json(path)
        .map_err(|error| registry_error(path, error))?
        .ok_or_else(|| registry_error(path, "registry disappeared during migration"))?;
    let value: serde_json::Value =
        serde_json::from_slice(&bytes).map_err(|error| registry_error(path, error))?;
    value
        .get("schema_version")
        .and_then(serde_json::Value::as_u64)
        .and_then(|version| u32::try_from(version).ok())
        .ok_or_else(|| registry_error(path, "schema_version is absent or invalid"))
}

pub(crate) fn read_persisted_json(path: &Path) -> std::io::Result<Option<(Vec<u8>, String)>> {
    if !path.exists() {
        return Ok(None);
    }
    let _lock = RegistryFileLock::acquire(path)?;
    match fs::read(path) {
        Ok(bytes) => {
            let digest = digest_bytes(&bytes);
            Ok(Some((bytes, digest)))
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

pub(crate) fn write_persisted_json(
    path: &Path,
    bytes: &[u8],
    expected_hash: Option<&str>,
) -> Result<String, SourceError> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    fs::create_dir_all(parent).map_err(|error| registry_error(path, error))?;
    let _lock = RegistryFileLock::acquire(path)
        .map_err(|error| registry_error(path, format!("cannot acquire writer lock: {error}")))?;
    serde_json::from_slice::<serde_json::Value>(bytes)
        .map_err(|error| registry_error(path, format!("refusing invalid JSON write: {error}")))?;
    let current = match fs::read(path) {
        Ok(existing) => Some(digest_bytes(&existing)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(registry_error(path, error)),
    };
    if current.as_deref() != expected_hash {
        return Err(registry_error(
            path,
            "concurrent update detected; reload before writing",
        ));
    }
    let nonce = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let suffix = format!("{}-{nonce}", std::process::id());
    let file_name = path.file_name().unwrap_or_default().to_string_lossy();
    let temp = parent.join(format!(".{file_name}.{suffix}.tmp"));
    let backup = parent.join(format!(".{file_name}.{suffix}.bak"));
    let result = (|| -> std::io::Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        let had_prior = path.exists();
        if had_prior {
            fs::rename(path, &backup)?;
        }
        if let Err(error) = fs::rename(&temp, path) {
            if had_prior {
                let _ = fs::rename(&backup, path);
            }
            return Err(error);
        }
        if let Some(parent) = path.parent()
            && let Ok(directory) = File::open(parent)
        {
            let _ = directory.sync_all();
        }
        Ok(())
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&temp);
        return Err(registry_error(
            path,
            format!("atomic persistence failed; prior backup retained when created: {error}"),
        ));
    }
    Ok(digest_bytes(bytes))
}

fn digest_bytes(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

struct RegistryFileLock {
    path: PathBuf,
}

impl RegistryFileLock {
    fn acquire(registry: &Path) -> std::io::Result<Self> {
        let lock_path = PathBuf::from(format!("{}.lock", registry.display()));
        let started = std::time::Instant::now();
        loop {
            match OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&lock_path)
            {
                Ok(mut file) => {
                    writeln!(file, "pid={}", std::process::id())?;
                    file.sync_all()?;
                    return Ok(Self { path: lock_path });
                }
                Err(error)
                    if error.kind() == std::io::ErrorKind::AlreadyExists
                        && started.elapsed() < std::time::Duration::from_secs(3) =>
                {
                    std::thread::sleep(std::time::Duration::from_millis(10));
                }
                Err(error) => return Err(error),
            }
        }
    }
}

impl Drop for RegistryFileLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn validate_https_url(value: &str) -> Result<(), SourceError> {
    let url = reqwest::Url::parse(value).map_err(|_| SourceError::InvalidUrl)?;
    if url.scheme() != "https" || url.host_str().is_none() {
        return Err(SourceError::InvalidUrl);
    }
    if !url.username().is_empty() || url.password().is_some() {
        return Err(SourceError::InvalidUrl);
    }
    Ok(())
}

fn validate_sha256(value: &str) -> Result<(), SourceError> {
    if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(SourceError::InvalidResponse(
            "SHA256 must contain exactly 64 hexadecimal characters".into(),
        ));
    }
    Ok(())
}

fn copy_hash_limited(
    reader: &mut impl Read,
    writer: &mut impl Write,
    limit: u64,
) -> Result<(String, u64, Vec<u8>), SourceError> {
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    let mut first = Vec::new();
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > limit {
            return Err(SourceError::TooLarge(limit));
        }
        if first.len() < 16 {
            first.extend_from_slice(&buffer[..read.min(16 - first.len())]);
        }
        hasher.update(&buffer[..read]);
        writer.write_all(&buffer[..read])?;
    }
    let sha = hasher
        .finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    Ok((sha, total, first))
}

fn hash_file(path: &Path, limit: u64) -> Result<(String, u64), SourceError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut total = 0u64;
    let mut buffer = [0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        total = total.saturating_add(read as u64);
        if total > limit {
            return Err(SourceError::TooLarge(limit));
        }
        hasher.update(&buffer[..read]);
    }
    Ok((
        hasher
            .finalize()
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect(),
        total,
    ))
}

fn detect_format(name: &std::ffi::OsStr, signature: &[u8]) -> Result<String, SourceError> {
    let extension = Path::new(name)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    let format = if signature.starts_with(b"%PDF-") && extension == "pdf" {
        "pdf"
    } else if signature.starts_with(b"PK\x03\x04")
        && matches!(extension.as_str(), "zip" | "xlsx" | "docx")
    {
        extension.as_str()
    } else if matches!(
        extension.as_str(),
        "txt"
            | "md"
            | "markdown"
            | "html"
            | "htm"
            | "xml"
            | "json"
            | "csv"
            | "rs"
            | "c"
            | "h"
            | "cc"
            | "cpp"
            | "hpp"
            | "asm"
            | "s"
            | "toml"
            | "yaml"
            | "yml"
            | "ps1"
            | "py"
            | "sh"
            | "bat"
            | "js"
            | "ts"
            | "go"
            | "java"
            | "cs"
            | "sql"
            | "cmake"
    ) {
        "text"
    } else {
        return Err(SourceError::UnsupportedFormat);
    };
    if format == "text" && std::str::from_utf8(signature).is_err() {
        return Err(SourceError::InvalidUtf8);
    }
    Ok(format.into())
}

fn now_unix() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    fn temp() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "specweave-sources-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }
    fn record() -> OfficialSource {
        OfficialSource {
            id: "vendor-doc-1".into(),
            producer: "Example Vendor".into(),
            document_title: None,
            resource_kind: SourceResourceKind::DownloadableDocument,
            quarantined: false,
            category: "CPU".into(),
            architecture: "x86_64".into(),
            device_family: None,
            version: None,
            expected_format: Some("pdf".into()),
            expected_sha256: None,
            metadata_provenance: BTreeMap::new(),
            evidence: Vec::new(),
            publication_url: "https://vendor.invalid/spec".into(),
            download_url: Some("https://vendor.invalid/spec.pdf".into()),
            document_id: None,
            revision: None,
            publication_date: None,
            sha256: None,
            etag: None,
            last_modified: None,
            last_checked_unix: None,
            license: None,
            restrictions: None,
            auto_update_authorized: false,
            authenticity_status: SourceStatus::Unverified,
            update_status: SourceStatus::Unverified,
            scope: SourceScope::Library,
            last_error: None,
        }
    }

    fn revision(source_id: &str, version: &str, sha256: char) -> SourceRevision {
        SourceRevision {
            id: format!("revision-{source_id}-{version}"),
            source_id: source_id.into(),
            revision: Some(version.into()),
            version: None,
            publication_date: Some("2026-03-01".into()),
            sha256: sha256.to_string().repeat(64),
            size_bytes: 10,
            format: "pdf".into(),
            relative_path: format!("docs/{source_id}-{version}.pdf"),
            downloaded_at_unix: version.parse().unwrap_or_default(),
            etag: None,
            last_modified: None,
            integrity_status: SourceStatus::Verified,
            authenticity_status: SourceStatus::Unverified,
            indexing_status: SourceStatus::Verified,
            active: version == "10",
        }
    }

    #[test]
    fn acquisition_requires_direct_safe_artifact_and_rejects_html_quarantine_and_invalid_urls() {
        let mut source = record();
        assert!(source.can_download());
        source.resource_kind = SourceResourceKind::HtmlDocumentation;
        assert!(!source.can_download());
        source.resource_kind = SourceResourceKind::DownloadableDocument;
        source.quarantined = true;
        assert!(!source.can_download());
        source.quarantined = false;
        source.download_url = None;
        assert!(!source.can_download());
        source.download_url = Some("https://user:pass@vendor.invalid/spec.pdf".into());
        assert!(!source.can_download());
        source.download_url = Some("http://vendor.invalid/spec.pdf".into());
        assert!(!source.can_download());
    }

    #[test]
    fn failed_manual_verification_is_persisted_as_activity_without_losing_source() {
        let root = temp();
        let path = root.join("sources.json");
        let mut registry = OfficialSourceRegistry::open(&path).unwrap();
        registry.register(record()).unwrap();
        drop(registry);
        let mut raw: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        raw["future_registry_field"] = serde_json::json!({"preserve": true});
        raw["sources"][0]["future_source_field"] = serde_json::json!("retained");
        raw["sources"][0]["evidence"] = serde_json::json!([
            {"field": "revision", "value": "synthetic", "provenance": "Unknown", "future_evidence_field": 17}
        ]);
        fs::write(&path, serde_json::to_vec_pretty(&raw).unwrap()).unwrap();
        let mut registry = OfficialSourceRegistry::open(&path).unwrap();
        registry
            .record_verification_failure(
                "vendor-doc-1",
                SourceStatus::Unreachable,
                "synthetic network failure",
            )
            .unwrap();
        let reloaded = OfficialSourceRegistry::open(&path).unwrap();
        assert_eq!(reloaded.records().len(), 1);
        assert_eq!(
            reloaded.records()[0].update_status,
            SourceStatus::Unreachable
        );
        assert_eq!(
            reloaded.records()[0].last_error.as_deref(),
            Some("synthetic network failure")
        );
        assert_eq!(
            reloaded.activities().last().unwrap().event,
            "manual-check-failed"
        );
        let raw: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(raw["future_registry_field"]["preserve"], true);
        assert_eq!(raw["sources"][0]["future_source_field"], "retained");
        assert_eq!(
            raw["sources"][0]["evidence"][0]["future_evidence_field"],
            17
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn registered_revisions_group_once_and_keep_history_and_alternate_urls() {
        let mut first = record();
        first.document_title = Some("Example CPU Programming Guide".into());
        first.document_id = Some("DOC-9".into());
        first.revision = Some("9".into());
        first
            .metadata_provenance
            .insert("revision".into(), MetadataProvenance::SourceAttested);
        first.update_status = SourceStatus::Verified;
        let mut second = first.clone();
        second.id = "vendor-doc-10".into();
        second.revision = Some("10".into());
        second.publication_url = "https://vendor.invalid/archive/guide".into();
        second.download_url = Some("https://vendor.invalid/archive/guide-10.pdf".into());

        let groups = group_registered_sources(
            &[first, second],
            &[
                revision("vendor-doc-1", "9", 'a'),
                revision("vendor-doc-10", "10", 'b'),
            ],
        );
        assert_eq!(groups.len(), 1);
        let group = &groups[0];
        assert_eq!(group.sources.len(), 2);
        assert_eq!(group.revisions.len(), 2);
        assert_eq!(group.alternate_urls.len(), 4);
        assert_eq!(group.remote_revision.as_deref(), Some("10"));
        assert!(group.remote_revision_verified);
        assert_eq!(group.revision_ordering, crate::RevisionOrdering::Ordered);
        assert!(
            group
                .revisions
                .iter()
                .all(|revision| revision.authenticity_status == SourceStatus::Unverified)
        );
    }

    #[test]
    fn weak_metadata_keeps_sources_separate_but_complete_metadata_groups() {
        let mut first = record();
        first.document_title = None;
        let mut second = first.clone();
        second.id = "vendor-doc-2".into();
        assert_eq!(
            group_registered_sources(&[first.clone(), second.clone()], &[]).len(),
            2
        );

        first.document_title = Some("Example CPU Programming Guide".into());
        second.document_title = first.document_title.clone();
        assert_eq!(group_registered_sources(&[first, second], &[]).len(), 1);
    }

    #[test]
    fn unknown_or_incomparable_registered_revisions_have_no_latest_choice() {
        let mut first = record();
        first.document_id = Some("DOC-9".into());
        first.revision = Some("Rev A".into());
        let mut second = first.clone();
        second.id = "vendor-doc-2".into();
        second.revision = Some("Final".into());
        second.update_status = SourceStatus::Verified;
        let group = group_registered_sources(&[first, second], &[]).remove(0);
        assert_eq!(group.remote_revision, None);
        assert_eq!(group.revision_ordering, crate::RevisionOrdering::Ambiguous);
    }

    #[test]
    fn existing_source_registry_json_opens_without_rewrite_or_schema_change() {
        let root = temp();
        let path = root.join("sources-v4.json");
        let bytes = br#"{"schema_version":4,"sources":[{"id":"legacy-source","producer":"Example Vendor","category":"CPU","architecture":"x86_64","publication_url":"https://vendor.invalid/spec","authenticity_status":"Unverified","update_status":"Unverified","scope":"Library"}]}"#;
        fs::write(&path, bytes).unwrap();
        let registry = OfficialSourceRegistry::open(&path).unwrap();
        let groups = group_registered_sources(registry.records(), registry.revisions());
        assert_eq!(groups.len(), 1);
        assert_eq!(groups[0].title, "legacy-source");
        assert_eq!(
            groups[0].revision_ordering,
            crate::RevisionOrdering::Unknown
        );
        let snapshot = crate::StudioApplication::source_registry_snapshot(&path).unwrap();
        assert_eq!(snapshot.sources.len(), 1);
        assert_eq!(snapshot.groups, groups);
        assert!(snapshot.activities.is_empty());
        assert_eq!(fs::read(path).unwrap(), bytes);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn local_document_matching_uses_publication_ids_and_exact_hashes_not_titles() {
        let mut source = record();
        source.document_id = Some("DOC-9".into());
        let group =
            group_registered_sources(&[source], &[revision("vendor-doc-1", "9", 'a')]).remove(0);
        let document =
            |path: &str, publication_id: Option<&str>, hash: char| crate::DocumentMetadata {
                id: path.into(),
                path: path.into(),
                name: "Example CPU Programming Guide.pdf".into(),
                format: Some("pdf".into()),
                size_bytes: Some(10),
                sha256: Some(hash.to_string().repeat(64)),
                source_type: None,
                title: "Example CPU Programming Guide".into(),
                producer: "Example Vendor".into(),
                publication_id: publication_id.map(str::to_owned),
                revision: None,
                published: None,
                architecture: None,
                family: None,
                doc_type: None,
                license: None,
                restrictions: None,
                status: None,
                metadata_json: None,
            };
        let indexed = [
            document("by-id.pdf", Some("DOC-9"), 'c'),
            document("by-hash.pdf", None, 'a'),
            document("same-title-only.pdf", None, 'd'),
        ];
        let matches = match_registered_local_documents(&group, &indexed);
        assert_eq!(
            matches
                .iter()
                .map(|document| document.path.as_str())
                .collect::<Vec<_>>(),
            vec!["by-hash.pdf", "by-id.pdf"]
        );
    }

    fn scale_fixture(
        logical_documents: usize,
    ) -> (
        Vec<OfficialSource>,
        Vec<SourceRevision>,
        Vec<crate::DocumentMetadata>,
    ) {
        let producers = [
            "Acme Systems",
            "Northstar Silicon",
            "Vector Devices",
            "Orion Labs",
            "Pioneer Components",
            "Summit Hardware",
            "BluePeak Tech",
            "Redwood Logic",
            "Aster Micro",
            "Cobalt Group",
            "Nova Compute",
            "Meridian Electronics",
        ];
        let categories = [
            "CPU", "Chipset", "Network", "Storage", "Graphics", "Platform",
        ];
        let mut sources = Vec::with_capacity(logical_documents * 2);
        let mut revisions = Vec::with_capacity(logical_documents / 2);
        let mut indexed = Vec::with_capacity(logical_documents);
        for index in 0..logical_documents {
            let id = format!("source-{index:05}-r2");
            let document_id = format!("DOC-{index:05}");
            let producer = producers[index % producers.len()];
            let category = categories[(index / 3) % categories.len()];
            let title = format!("{} {} Technical Reference", producer, index % 1200);
            let mut current = record();
            current.id = id.clone();
            current.producer = producer.into();
            current.category = category.into();
            current.architecture = if index % 3 == 0 { "x86_64" } else { "arm64" }.into();
            current.device_family = Some(format!("Family {}", index % 48));
            current.document_title = Some(title.clone());
            current.document_id = Some(document_id.clone());
            current.revision = Some("2".into());
            current.publication_url = format!("https://docs.example.invalid/{document_id}");
            current.download_url =
                Some(format!("https://cdn.example.invalid/{document_id}-r2.pdf"));
            current.update_status = if index % 4 == 0 {
                SourceStatus::Verified
            } else {
                SourceStatus::Unverified
            };
            if index % 4 == 0 {
                current
                    .metadata_provenance
                    .insert("revision".into(), MetadataProvenance::SourceAttested);
            }
            sources.push(current.clone());

            if index % 5 == 0 {
                let mut older = current.clone();
                older.id = format!("source-{index:05}-r1");
                older.revision = Some("1".into());
                older.publication_url = format!("https://archive.example.invalid/{document_id}");
                older.download_url =
                    Some(format!("https://cdn.example.invalid/{document_id}-r1.pdf"));
                older.update_status = SourceStatus::Unverified;
                sources.push(older.clone());
                let mut historical = revision(&older.id, "1", 'a');
                historical.active = false;
                historical.sha256 = format!("{:064x}", index + 100_000);
                revisions.push(historical);
            }
            let mut active = revision(&id, "2", 'b');
            active.active = true;
            let hash = format!("{index:064x}");
            active.sha256 = hash.clone();
            revisions.push(active);
            indexed.push(crate::DocumentMetadata {
                id: format!("indexed-{index:05}"),
                path: format!("library/{category}/{document_id}.pdf"),
                name: format!("{document_id}.pdf"),
                format: Some("pdf".into()),
                size_bytes: Some(64 * 1024),
                sha256: Some(hash),
                source_type: Some("SOURCE_DOCUMENT".into()),
                title,
                producer: producer.into(),
                publication_id: Some(document_id),
                revision: Some("2".into()),
                published: None,
                architecture: Some("x86_64".into()),
                family: Some(format!("Family {}", index % 48)),
                doc_type: Some(category.into()),
                license: None,
                restrictions: None,
                status: None,
                metadata_json: None,
            });
        }
        (sources, revisions, indexed)
    }

    #[test]
    #[ignore = "manual Release scale benchmark; set SPECWEAVE_SCALE_COUNTS=10000,50000"]
    fn benchmark_registered_library_grouping_and_matching_release() {
        let counts =
            std::env::var("SPECWEAVE_SCALE_COUNTS").unwrap_or_else(|_| "10000,50000".into());
        for count in counts
            .split(',')
            .filter_map(|value| value.trim().parse::<usize>().ok())
        {
            let (sources, revisions, indexed) = scale_fixture(count);
            let grouping_started = std::time::Instant::now();
            let groups = group_registered_sources(&sources, &revisions);
            let grouping_elapsed = grouping_started.elapsed();
            let matching_started = std::time::Instant::now();
            let matched = match_registered_local_documents_by_group(&groups, &indexed)
                .values()
                .map(Vec::len)
                .sum::<usize>();
            let matching_elapsed = matching_started.elapsed();
            println!(
                "scale logical={count} sources={} revisions={} indexed={} groups={} matched={} grouping_ms={} indexed_match_ms={}",
                sources.len(),
                revisions.len(),
                indexed.len(),
                groups.len(),
                matched,
                grouping_elapsed.as_millis(),
                matching_elapsed.as_millis()
            );
            assert_eq!(groups.len(), count);
            assert_eq!(matched, count);
        }
    }

    #[test]
    fn indexed_group_matcher_matches_reference_results_for_large_library() {
        let (sources, revisions, indexed) = scale_fixture(10_000);
        let groups = group_registered_sources(&sources, &revisions);
        let batch = match_registered_local_documents_by_group(&groups, &indexed);
        assert_eq!(groups.len(), 10_000);
        assert_eq!(batch.len(), groups.len());
        for group in &groups {
            let expected = match_registered_local_documents(group, &indexed)
                .into_iter()
                .map(|document| document.path.as_str())
                .collect::<Vec<_>>();
            let actual = batch[&group.identity]
                .iter()
                .map(|document| document.path.as_str())
                .collect::<Vec<_>>();
            assert_eq!(actual, expected, "{}", group.identity);
        }
        let historical = groups
            .iter()
            .find(|group| group.identity.ends_with("doc-00000"))
            .expect("synthetic document group exists");
        assert_eq!(historical.sources.len(), 2);
        assert_eq!(historical.revisions.len(), 2);
        assert_eq!(historical.alternate_urls.len(), 4);
    }

    #[test]
    fn grouped_history_with_incomparable_revisions_never_selects_a_remote_latest() {
        let mut first = record();
        first.document_id = Some("DOC-AMBIGUOUS".into());
        first.document_title = Some("Synthetic reference".into());
        first.revision = Some("Rev-A".into());
        let mut second = first.clone();
        second.id = "vendor-doc-rev-b".into();
        second.revision = Some("2026-03".into());
        second.publication_url = "https://vendor.invalid/archive".into();
        second.download_url = Some("https://cdn.vendor.invalid/archive.pdf".into());
        let groups =
            group_registered_sources(&[first, second], &[revision("vendor-doc-1", "1", 'a')]);
        assert_eq!(groups.len(), 1);
        assert_eq!(
            groups[0].revision_ordering,
            crate::RevisionOrdering::Ambiguous
        );
        assert_eq!(groups[0].remote_revision, None);
        assert_eq!(groups[0].revisions.len(), 1);
        assert_eq!(groups[0].alternate_urls.len(), 4);
    }

    #[test]
    fn html_sources_cannot_be_scheduled_and_explicit_artifact_selection_is_idempotent() {
        let root = std::env::temp_dir().join(format!(
            "specweave-source-eligibility-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("sources.json");
        let local_candidate = root.join("candidate.pdf");
        fs::write(&local_candidate, b"%PDF-1.7 synthetic").unwrap();
        let mut registry = OfficialSourceRegistry::open(&path).unwrap();
        let mut html = record();
        html.id = "html-doc".into();
        html.resource_kind = SourceResourceKind::HtmlDocumentation;
        html.download_url = None;
        registry.register(html).unwrap();
        assert!(
            registry
                .set_auto_update_authorized("html-doc", true)
                .is_err()
        );
        assert!(
            registry
                .stage_local_candidate("html-doc", &local_candidate, &root.join("stage"), 1024)
                .is_err()
        );
        registry
            .select_download_artifact("html-doc", "https://docs.example.invalid/manual.pdf")
            .unwrap();
        let bytes = fs::read(&path).unwrap();
        OfficialSourceRegistry::open(&path)
            .unwrap()
            .select_download_artifact("html-doc", "https://docs.example.invalid/manual.pdf")
            .unwrap();
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let migrated = OfficialSourceRegistry::open(path).unwrap();
        assert!(migrated.records()[0].can_download());
        assert!(!migrated.records()[0].auto_update_authorized);
        let mut migrated = migrated;
        migrated.set_quarantined("html-doc", true).unwrap();
        assert!(!migrated.records()[0].can_download());
        assert!(
            migrated
                .stage_local_candidate("html-doc", &local_candidate, &root.join("stage-2"), 1024)
                .is_err()
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn legacy_auto_update_permission_is_not_carried_forward_without_current_eligibility() {
        let root = std::env::temp_dir().join(format!(
            "specweave-source-legacy-eligibility-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        let path = root.join("sources.json");
        let mut legacy_source = record();
        legacy_source.auto_update_authorized = true;
        let mut value = serde_json::to_value(RegistryData {
            schema_version: 3,
            sources: vec![legacy_source],
            revisions: vec![],
            activities: vec![],
            categories: vec![],
        })
        .unwrap();
        value["sources"][0]
            .as_object_mut()
            .unwrap()
            .remove("resource_kind");
        value["sources"][0]
            .as_object_mut()
            .unwrap()
            .remove("quarantined");
        fs::write(&path, serde_json::to_vec(&value).unwrap()).unwrap();
        let migrated = OfficialSourceRegistry::open(&path).unwrap();
        assert_eq!(
            migrated.records()[0].resource_kind,
            SourceResourceKind::DownloadableDocument
        );
        assert!(!migrated.records()[0].auto_update_authorized);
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
    fn catalog_json_is_rejected_as_source_registry_without_mutating_the_file() {
        let root = temp();
        let path = root.join("registry.json");
        let bytes = br#"{"schema_version":1,"catalogs":[],"candidates":[],"reports":[]}"#;
        fs::write(&path, bytes).unwrap();
        let error = OfficialSourceRegistry::open(&path).unwrap_err().to_string();
        assert!(error.contains(&path.display().to_string()));
        assert!(error.contains("sources"));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn stale_registry_instance_cannot_overwrite_a_concurrent_update() {
        let root = temp();
        let path = root.join("sources.json");
        let mut first = OfficialSourceRegistry::open(&path).unwrap();
        let mut stale = OfficialSourceRegistry::open(&path).unwrap();
        first.register(record()).unwrap();
        first.check_network("vendor-doc-1").unwrap();
        let mut other = record();
        other.id = "another-source".into();
        let error = stale.register(other).unwrap_err().to_string();
        assert!(error.contains("concurrent update detected"));
        let reopened = OfficialSourceRegistry::open(&path).unwrap();
        assert_eq!(reopened.records().len(), 1);
        assert_eq!(reopened.records()[0].id, "vendor-doc-1");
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
    fn schema_migration_is_validated_backed_up_and_repeatable() {
        let root = temp();
        let path = root.join("sources.json");
        fs::write(
            &path,
            br#"{"schema_version":2,"sources":[],"revisions":[],"activities":[],"categories":[]}"#,
        )
        .unwrap();
        let registry = OfficialSourceRegistry::open(&path).unwrap();
        assert_eq!(registry.data.schema_version, 4);
        let migrated: serde_json::Value =
            serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(migrated["schema_version"], 4);
        let backups = fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "bak"))
            .count();
        assert_eq!(backups, 1);
        let _ = OfficialSourceRegistry::open(&path).unwrap();
        let after = fs::read_dir(&root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| entry.path().extension().is_some_and(|ext| ext == "bak"))
            .count();
        assert_eq!(after, backups);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn source_schema_migration_preserves_custom_categories_and_activity_arrays() {
        let root = temp();
        let path = root.join("sources.json");
        let legacy = serde_json::json!({
            "schema_version": 2,
            "sources": [],
            "revisions": [],
            "activities": [],
            "categories": [{"id":"custom-bus","label":"Custom bus","parent_id":null}]
        });
        fs::write(&path, serde_json::to_vec(&legacy).unwrap()).unwrap();
        let registry = OfficialSourceRegistry::open(&path).unwrap();
        assert_eq!(registry.categories()[0].id, "custom-bus");
        let current: serde_json::Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(current["schema_version"], 4);
        assert_eq!(current["categories"][0]["id"], "custom-bus");
        assert!(current["activities"].as_array().unwrap().is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn truncated_registry_fails_with_path_and_is_not_reinitialized() {
        let root = temp();
        let path = root.join("sources.json");
        let bytes = b"{\"schema_version\":2,\"sources\":[";
        fs::write(&path, bytes).unwrap();
        let error = OfficialSourceRegistry::open(&path).unwrap_err().to_string();
        assert!(error.contains(&path.display().to_string()));
        assert_eq!(fs::read(&path).unwrap(), bytes);
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn registry_persists_unverified_source_and_records_network_limitation() {
        let root = temp();
        let path = root.join("sources.json");
        let mut registry = OfficialSourceRegistry::open(&path).unwrap();
        registry.register(record()).unwrap();
        registry.check_network("vendor-doc-1").unwrap();
        let reopened = OfficialSourceRegistry::open(&path).unwrap();
        assert_eq!(
            reopened.records()[0].authenticity_status,
            SourceStatus::Unverified
        );
        assert_eq!(
            reopened.records()[0].update_status,
            SourceStatus::Unsupported
        );
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn local_candidate_is_staged_with_hash_but_never_authenticated() {
        let root = temp();
        let input = root.join("manual.pdf");
        fs::write(&input, b"%PDF-1.7 synthetic").unwrap();
        let path = root.join("sources.json");
        let mut registry = OfficialSourceRegistry::open(path).unwrap();
        registry.register(record()).unwrap();
        let candidate = registry
            .stage_local_candidate("vendor-doc-1", &input, &root.join("stage"), 1024)
            .unwrap();
        assert_eq!(candidate.authenticity, SourceStatus::Unverified);
        assert_eq!(candidate.integrity, SourceStatus::Verified);
        assert_eq!(
            fs::read(candidate.staged_path).unwrap(),
            b"%PDF-1.7 synthetic"
        );
        let _ = fs::remove_dir_all(root);
    }
}
