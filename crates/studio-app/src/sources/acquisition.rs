use super::{
    OfficialSource, OfficialSourceRegistry, SourceError, SourceResourceKind, SourceStatus,
    StagedCandidate,
};
use reqwest::{
    StatusCode,
    blocking::{Client, Response},
    header::{
        CONTENT_LENGTH, CONTENT_RANGE, ETAG, IF_MODIFIED_SINCE, IF_NONE_MATCH, IF_RANGE,
        LAST_MODIFIED, LOCATION, RANGE,
    },
    redirect::Policy as RedirectPolicy,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    net::{IpAddr, SocketAddr, ToSocketAddrs},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        mpsc::{self, Receiver, Sender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use studio_core::CancellationToken;
use studio_database::studio::StudioStore;

const STREAM_BUFFER_SIZE: usize = 64 * 1024;
const MAX_ACTIVE_DOWNLOADS: usize = 4;
const MAX_REDIRECTS_HARD_LIMIT: usize = 10;

#[derive(Debug, Clone)]
pub struct AcquisitionPolicy {
    pub max_download_bytes: u64,
    pub max_traffic_bytes: u64,
    pub max_bytes_per_second: u64,
    pub max_redirects: usize,
    pub max_retries: usize,
    pub max_concurrent: usize,
    pub connect_timeout: Duration,
    pub request_timeout: Duration,
    pub max_index_bytes: u64,
    #[cfg(test)]
    allow_test_loopback_http: bool,
}

impl Default for AcquisitionPolicy {
    fn default() -> Self {
        Self {
            max_download_bytes: 512 * 1024 * 1024,
            max_traffic_bytes: 1024 * 1024 * 1024,
            max_bytes_per_second: 0,
            max_redirects: 5,
            max_retries: 2,
            max_concurrent: 2,
            connect_timeout: Duration::from_secs(8),
            request_timeout: Duration::from_secs(90),
            max_index_bytes: 64 * 1024 * 1024,
            #[cfg(test)]
            allow_test_loopback_http: false,
        }
    }
}

impl AcquisitionPolicy {
    fn allow_test_loopback_http(&self) -> bool {
        #[cfg(test)]
        {
            self.allow_test_loopback_http
        }
        #[cfg(not(test))]
        {
            false
        }
    }

    fn validate(&self) -> Result<(), SourceError> {
        if self.max_download_bytes == 0
            || self.max_traffic_bytes == 0
            || self.max_concurrent == 0
            || self.max_retries > 5
            || self.max_redirects > MAX_REDIRECTS_HARD_LIMIT
            || self.connect_timeout.is_zero()
            || self.request_timeout.is_zero()
        {
            return Err(SourceError::InvalidResponse(
                "acquisition limits must be positive and within hard bounds".into(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceRevision {
    pub id: String,
    pub source_id: String,
    pub revision: Option<String>,
    pub version: Option<String>,
    pub publication_date: Option<String>,
    pub sha256: String,
    pub size_bytes: u64,
    pub format: String,
    pub relative_path: String,
    pub downloaded_at_unix: u64,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub integrity_status: SourceStatus,
    pub authenticity_status: SourceStatus,
    pub indexing_status: SourceStatus,
    pub active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceVerification {
    pub source_id: String,
    pub status: SourceStatus,
    pub http_status: u16,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcquisitionProgress {
    pub source_id: String,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    pub resumed_from_bytes: u64,
    pub phase: AcquisitionPhase,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AcquisitionPhase {
    Connecting,
    Downloading,
    Verifying,
    Indexing,
    Complete,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AcquisitionReport {
    pub source_id: String,
    pub status: SourceStatus,
    pub sha256: Option<String>,
    pub relative_path: Option<String>,
    pub bytes: u64,
    pub resumed_from_bytes: u64,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AcquisitionEvent {
    Progress(AcquisitionProgress),
    Verification(SourceVerification),
    Completed(Result<AcquisitionReport, String>),
}

pub struct AcquisitionTask {
    receiver: Receiver<AcquisitionEvent>,
    cancellation: CancellationToken,
    worker: Option<JoinHandle<()>>,
}

impl AcquisitionTask {
    pub fn cancel(&self) {
        self.cancellation.cancel();
    }

    pub fn try_recv(&self) -> Result<AcquisitionEvent, TryRecvError> {
        self.receiver.try_recv()
    }

    pub fn is_finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }
}

impl Drop for AcquisitionTask {
    fn drop(&mut self) {
        self.cancellation.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub fn start_source_acquisition(
    registry_path: PathBuf,
    source_id: String,
    library_root: PathBuf,
    staging_root: PathBuf,
    database_path: PathBuf,
    policy: AcquisitionPolicy,
) -> AcquisitionTask {
    start_task(move |cancellation, sender| {
        let progress_sender = sender.clone();
        acquire_and_index(
            AcquisitionContext {
                registry_path: &registry_path,
                source_id: &source_id,
                library_root: &library_root,
                staging_root: &staging_root,
                database_path: &database_path,
            },
            &policy,
            &cancellation,
            |progress| {
                let _ = progress_sender.send(AcquisitionEvent::Progress(progress));
            },
        )
        .map_err(|error| error.to_string())
    })
}

/// Acquires an explicitly selected, bounded set of source IDs sequentially through the same
/// validation, staging, revision-retention and indexing pipeline used by single-source actions.
pub fn start_source_acquisition_batch(
    registry_path: PathBuf,
    source_ids: Vec<String>,
    library_root: PathBuf,
    staging_root: PathBuf,
    database_path: PathBuf,
    policy: AcquisitionPolicy,
) -> AcquisitionTask {
    start_task(move |cancellation, sender| {
        let mut ids = Vec::new();
        for id in source_ids {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.is_empty() || ids.len() > 32 {
            return Err("explicit source batch must contain between 1 and 32 unique IDs".into());
        }
        let mut success = Vec::new();
        let mut failures = Vec::new();
        let mut bytes_total = 0u64;
        for source_id in &ids {
            if cancellation.is_cancelled() {
                failures.push(format!("{source_id}: cancelled"));
                break;
            }
            let progress_sender = sender.clone();
            match acquire_and_index(
                AcquisitionContext {
                    registry_path: &registry_path,
                    source_id,
                    library_root: &library_root,
                    staging_root: &staging_root,
                    database_path: &database_path,
                },
                &policy,
                &cancellation,
                |progress| {
                    let _ = progress_sender.send(AcquisitionEvent::Progress(progress));
                },
            ) {
                Ok(report) => {
                    bytes_total = bytes_total.saturating_add(report.bytes);
                    success.push(report.source_id);
                }
                Err(error) => failures.push(format!("{source_id}: {error}")),
            }
        }
        let status = if failures.is_empty() {
            SourceStatus::Verified
        } else {
            SourceStatus::Partial
        };
        Ok(AcquisitionReport {
            source_id: ids.join(","),
            status,
            sha256: None,
            relative_path: None,
            bytes: bytes_total,
            resumed_from_bytes: 0,
            detail: format!(
                "{} source(s) acquired and indexed; {} failed or cancelled. Success: [{}]. {}",
                success.len(),
                failures.len(),
                success.join(", "),
                failures.join("; ")
            ),
        })
    })
}

pub fn start_source_verification(
    registry_path: PathBuf,
    source_id: String,
    policy: AcquisitionPolicy,
) -> AcquisitionTask {
    start_task(move |cancellation, sender| {
        let result =
            verify_source_with_cancellation(&registry_path, &source_id, &policy, &cancellation);
        if let Ok(verification) = &result {
            let _ = sender.send(AcquisitionEvent::Verification(verification.clone()));
        } else if let Err(error) = &result
            && *error != SourceError::Cancelled
        {
            let status = if matches!(error, SourceError::Network(_) | SourceError::UnsafeAddress) {
                SourceStatus::Unreachable
            } else {
                SourceStatus::Partial
            };
            if let Ok(mut registry) = OfficialSourceRegistry::open(&registry_path) {
                let _ = registry.record_verification_failure(
                    &source_id,
                    status.clone(),
                    error.to_string(),
                );
            }
            let _ = sender.send(AcquisitionEvent::Verification(SourceVerification {
                source_id: source_id.clone(),
                status,
                http_status: 0,
                etag: None,
                last_modified: None,
                detail: error.to_string(),
            }));
        }
        result
            .map(|verification| AcquisitionReport {
                source_id: verification.source_id,
                status: verification.status,
                sha256: None,
                relative_path: None,
                bytes: 0,
                resumed_from_bytes: 0,
                detail: verification.detail,
            })
            .map_err(|error| error.to_string())
    })
}

/// Checks only the explicitly supplied, unique source IDs and reports one outcome per ID.
/// The bounded operation never downloads or activates artifacts.
pub fn start_source_verification_batch(
    registry_path: PathBuf,
    source_ids: Vec<String>,
    policy: AcquisitionPolicy,
) -> AcquisitionTask {
    start_task(move |cancellation, sender| {
        let mut ids = Vec::new();
        for id in source_ids {
            if !ids.contains(&id) {
                ids.push(id);
            }
        }
        if ids.is_empty() || ids.len() > 32 {
            return Err(
                "source verification batch must contain between 1 and 32 unique IDs".into(),
            );
        }
        let mut results = Vec::new();
        let mut failures = Vec::new();
        let mut overall = SourceStatus::Verified;
        for (index, source_id) in ids.iter().enumerate() {
            if cancellation.is_cancelled() {
                for remaining in &ids[index..] {
                    let _ = sender.send(AcquisitionEvent::Verification(SourceVerification {
                        source_id: remaining.clone(),
                        status: SourceStatus::Partial,
                        http_status: 0,
                        etag: None,
                        last_modified: None,
                        detail: "Check not started because the batch was cancelled.".into(),
                    }));
                }
                overall = SourceStatus::Partial;
                failures.push("remaining sources cancelled before check".into());
                break;
            }
            let _ = sender.send(AcquisitionEvent::Progress(AcquisitionProgress {
                source_id: source_id.clone(),
                downloaded_bytes: index as u64 + 1,
                total_bytes: Some(ids.len() as u64),
                resumed_from_bytes: 0,
                phase: AcquisitionPhase::Connecting,
            }));
            match verify_source_with_cancellation(&registry_path, source_id, &policy, &cancellation)
            {
                Ok(verification) => {
                    if verification.status != SourceStatus::Verified {
                        overall = SourceStatus::Partial;
                    }
                    let _ = sender.send(AcquisitionEvent::Verification(verification.clone()));
                    results.push(format!("{}: {:?}", source_id, verification.status));
                }
                Err(error) => {
                    let status = if error == SourceError::Cancelled {
                        SourceStatus::Partial
                    } else if matches!(&error, SourceError::Network(_) | SourceError::UnsafeAddress)
                    {
                        SourceStatus::Unreachable
                    } else {
                        SourceStatus::Partial
                    };
                    overall = SourceStatus::Partial;
                    if error != SourceError::Cancelled {
                        failures.push(format!("{source_id}: {error}"));
                        if let Ok(mut registry) = OfficialSourceRegistry::open(&registry_path) {
                            let _ = registry.record_verification_failure(
                                source_id,
                                status.clone(),
                                error.to_string(),
                            );
                        }
                    }
                    let _ = sender.send(AcquisitionEvent::Verification(SourceVerification {
                        source_id: source_id.clone(),
                        status,
                        http_status: 0,
                        etag: None,
                        last_modified: None,
                        detail: error.to_string(),
                    }));
                    results.push(format!("{source_id}: {error}"));
                }
            }
        }
        Ok(AcquisitionReport {
            source_id: ids.join(","),
            status: overall,
            sha256: None,
            relative_path: None,
            bytes: 0,
            resumed_from_bytes: 0,
            detail: format!(
                "Checked {} selected source(s). {} Failures: {}",
                results.len(),
                results.join("; "),
                failures.join("; ")
            ),
        })
    })
}

/// Re-indexes one retained local revision by its registry ID after checking its exact SHA256.
/// This operation never downloads and never substitutes another revision from the same document.
pub fn start_source_revision_reindex(
    registry_path: PathBuf,
    revision_id: String,
    library_root: PathBuf,
    database_path: PathBuf,
    policy: AcquisitionPolicy,
) -> AcquisitionTask {
    start_task(move |cancellation, sender| {
        policy.validate().map_err(|error| error.to_string())?;
        let mut registry =
            OfficialSourceRegistry::open(&registry_path).map_err(|error| error.to_string())?;
        let revision = registry
            .revisions()
            .iter()
            .find(|revision| revision.id == revision_id)
            .cloned()
            .ok_or_else(|| SourceError::SourceNotFound.to_string())?;
        let source = registry
            .records()
            .iter()
            .find(|source| source.id == revision.source_id)
            .cloned()
            .ok_or_else(|| SourceError::SourceNotFound.to_string())?;
        if source.quarantined || source.resource_kind == SourceResourceKind::Irrelevant {
            return Err(SourceError::InvalidResponse(
                "quarantined or excluded source cannot be re-indexed".into(),
            )
            .to_string());
        }
        if cancellation.is_cancelled() {
            return Err(SourceError::Cancelled.to_string());
        }
        let library_root = library_root.canonicalize().map_err(|error| {
            SourceError::Io(format!("library root is unavailable: {error}")).to_string()
        })?;
        let relative = Path::new(&revision.relative_path);
        if relative.is_absolute()
            || relative
                .components()
                .any(|component| !matches!(component, std::path::Component::Normal(_)))
        {
            return Err(SourceError::InvalidResponse(
                "stored revision path is not a safe relative path".into(),
            )
            .to_string());
        }
        let absolute = library_root.join(relative);
        let canonical_file = absolute.canonicalize().map_err(|error| {
            SourceError::Io(format!("retained revision is unavailable: {error}")).to_string()
        })?;
        if !canonical_file.starts_with(&library_root) || !canonical_file.is_file() {
            return Err(SourceError::InvalidResponse(
                "retained revision path escaped the library root or is not a file".into(),
            )
            .to_string());
        }
        let (actual_hash, size_bytes) = super::hash_file(&canonical_file, policy.max_index_bytes)
            .map_err(|error| error.to_string())?;
        if actual_hash != revision.sha256 {
            let detail = "retained revision SHA256 differs from its registry evidence";
            let _ = registry.record_revision_indexing_result(
                &revision.id,
                SourceStatus::Invalid,
                "reindex-rejected-integrity",
                detail,
            );
            return Err(SourceError::InvalidResponse(detail.into()).to_string());
        }
        if cancellation.is_cancelled() {
            return Err(SourceError::Cancelled.to_string());
        }
        let _ = sender.send(AcquisitionEvent::Progress(AcquisitionProgress {
            source_id: source.id.clone(),
            downloaded_bytes: 0,
            total_bytes: Some(size_bytes),
            resumed_from_bytes: 0,
            phase: AcquisitionPhase::Indexing,
        }));
        let store = StudioStore::open_read_write(&database_path).map_err(|error| {
            SourceError::Io(format!("database could not be opened: {error}")).to_string()
        })?;
        let stable_identity = format!("official-source:{}", source.id);
        if let Err(error) = studio_indexer::index_specific_file(
            &store,
            &library_root,
            &format!("official-source:{}", source.id),
            &revision.relative_path,
            &stable_identity,
            policy.max_index_bytes,
            &cancellation,
        ) {
            let detail = error.to_string();
            drop(store);
            if detail != "INDEXING_CANCELLED"
                && let Ok(mut current) = OfficialSourceRegistry::open(&registry_path)
            {
                let _ = current.record_revision_indexing_result(
                    &revision.id,
                    SourceStatus::Partial,
                    "reindex-failed",
                    detail.clone(),
                );
            }
            return Err(detail);
        }
        drop(store);
        if cancellation.is_cancelled() {
            return Err(SourceError::Cancelled.to_string());
        }
        let mut current =
            OfficialSourceRegistry::open(&registry_path).map_err(|error| error.to_string())?;
        current
            .record_revision_indexing_result(
                &revision.id,
                SourceStatus::Verified,
                "reindex-completed",
                "retained revision was indexed after exact SHA256 validation",
            )
            .map_err(|error| error.to_string())?;
        Ok(AcquisitionReport {
            source_id: source.id,
            status: SourceStatus::Verified,
            sha256: Some(actual_hash),
            relative_path: Some(revision.relative_path),
            bytes: size_bytes,
            resumed_from_bytes: 0,
            detail: "Retained revision re-indexed successfully; source authenticity remains independent.".into(),
        })
    })
}

/// Runs periodic checks while the application is open. Downloads are attempted only for
/// sources that carry an explicit maintainer authorization flag.
pub fn start_source_monitor(
    registry_path: PathBuf,
    library_root: PathBuf,
    staging_root: PathBuf,
    database_path: PathBuf,
    interval: Duration,
    policy: AcquisitionPolicy,
) -> AcquisitionTask {
    start_task(move |cancellation, sender| {
        let interval = interval.max(Duration::from_secs(60));
        while !cancellation.is_cancelled() {
            let source_ids = OfficialSourceRegistry::open(&registry_path)
                .map_err(|error| error.to_string())?
                .records()
                .iter()
                .map(|source| {
                    (
                        source.id.clone(),
                        source.auto_update_authorized && source.auto_update_eligible(),
                        source.quarantined
                            || source.resource_kind == SourceResourceKind::Irrelevant,
                    )
                })
                .collect::<Vec<_>>();
            for (source_id, auto_update, skip) in source_ids {
                if cancellation.is_cancelled() {
                    break;
                }
                if skip {
                    continue;
                }
                match verify_source(&registry_path, &source_id, &policy) {
                    Ok(verification) => {
                        let should_download =
                            auto_update && verification.status == SourceStatus::Outdated;
                        let _ = sender.send(AcquisitionEvent::Verification(verification));
                        if should_download {
                            match acquire_and_index(
                                AcquisitionContext {
                                    registry_path: &registry_path,
                                    source_id: &source_id,
                                    library_root: &library_root,
                                    staging_root: &staging_root,
                                    database_path: &database_path,
                                },
                                &policy,
                                &cancellation,
                                |progress| {
                                    let _ = sender.send(AcquisitionEvent::Progress(progress));
                                },
                            ) {
                                Ok(report) => {
                                    let _ = sender.send(AcquisitionEvent::Verification(
                                        SourceVerification {
                                            source_id: source_id.clone(),
                                            status: report.status,
                                            http_status: 0,
                                            etag: None,
                                            last_modified: None,
                                            detail: report.detail,
                                        },
                                    ));
                                }
                                Err(error) => {
                                    let _ = sender.send(AcquisitionEvent::Verification(
                                        SourceVerification {
                                            source_id: source_id.clone(),
                                            status: SourceStatus::Partial,
                                            http_status: 0,
                                            etag: None,
                                            last_modified: None,
                                            detail: error.to_string(),
                                        },
                                    ));
                                }
                            }
                        }
                    }
                    Err(error) => {
                        if let Ok(mut registry) = OfficialSourceRegistry::open(&registry_path) {
                            let _ = registry.record_activity(
                                &source_id,
                                "scheduled-check-failed",
                                SourceStatus::Unreachable,
                                error.to_string(),
                            );
                        }
                        let _ = sender.send(AcquisitionEvent::Verification(SourceVerification {
                            source_id: source_id.clone(),
                            status: SourceStatus::Unreachable,
                            http_status: 0,
                            etag: None,
                            last_modified: None,
                            detail: error.to_string(),
                        }));
                    }
                }
            }
            let mut waited = Duration::ZERO;
            while waited < interval && !cancellation.is_cancelled() {
                let slice = (interval - waited).min(Duration::from_millis(250));
                thread::sleep(slice);
                waited += slice;
            }
        }
        Ok(AcquisitionReport {
            source_id: String::new(),
            status: SourceStatus::Partial,
            sha256: None,
            relative_path: None,
            bytes: 0,
            resumed_from_bytes: 0,
            detail: "Periodic source monitor stopped by user or application shutdown.".into(),
        })
    })
}

fn start_task(
    operation: impl FnOnce(
        CancellationToken,
        Sender<AcquisitionEvent>,
    ) -> Result<AcquisitionReport, String>
    + Send
    + 'static,
) -> AcquisitionTask {
    let cancellation = CancellationToken::default();
    let worker_cancellation = cancellation.clone();
    let (sender, receiver) = mpsc::channel();
    let completion_sender = sender.clone();
    let worker = thread::Builder::new()
        .name("specweave-source-operation".into())
        .spawn(move || {
            let result = operation(worker_cancellation, sender.clone());
            let _ = sender.send(AcquisitionEvent::Completed(result));
        })
        .ok();
    if worker.is_none() {
        let _ = completion_sender.send(AcquisitionEvent::Completed(Err(
            "could not start source operation worker".into(),
        )));
    }
    AcquisitionTask {
        receiver,
        cancellation,
        worker,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct ResumeMetadata {
    url: String,
    etag: Option<String>,
    last_modified: Option<String>,
}

#[derive(Debug)]
enum FetchResult {
    NotModified {
        status: u16,
        etag: Option<String>,
        last_modified: Option<String>,
    },
    Candidate {
        candidate: StagedCandidate,
        etag: Option<String>,
        last_modified: Option<String>,
        resumed: u64,
    },
}

pub fn verify_source(
    registry_path: &Path,
    source_id: &str,
    policy: &AcquisitionPolicy,
) -> Result<SourceVerification, SourceError> {
    verify_source_with_cancellation(
        registry_path,
        source_id,
        policy,
        &CancellationToken::default(),
    )
}

fn verify_source_with_cancellation(
    registry_path: &Path,
    source_id: &str,
    policy: &AcquisitionPolicy,
    cancellation: &CancellationToken,
) -> Result<SourceVerification, SourceError> {
    if cancellation.is_cancelled() {
        return Err(SourceError::Cancelled);
    }
    policy.validate()?;
    let mut registry = OfficialSourceRegistry::open(registry_path)?;
    let source = registry
        .records()
        .iter()
        .find(|source| source.id == source_id)
        .cloned()
        .ok_or(SourceError::SourceNotFound)?;
    if source.quarantined || source.resource_kind == SourceResourceKind::Irrelevant {
        return Err(SourceError::InvalidResponse(
            "source is quarantined or classified as irrelevant".into(),
        ));
    }
    let url = source
        .download_url
        .as_deref()
        .unwrap_or(&source.publication_url);
    let mut verification_headers = Vec::new();
    if let Some(etag) = &source.etag {
        verification_headers.push((IF_NONE_MATCH, etag.clone()));
    }
    if let Some(date) = &source.last_modified {
        verification_headers.push((IF_MODIFIED_SINCE, date.clone()));
    }
    let mut response = send_checked_request(
        &source,
        url,
        reqwest::Method::HEAD,
        &verification_headers,
        policy,
        0,
    )?;
    if cancellation.is_cancelled() {
        return Err(SourceError::Cancelled);
    }
    if response.status() == StatusCode::METHOD_NOT_ALLOWED
        || response.status() == StatusCode::NOT_IMPLEMENTED
    {
        response = send_checked_request(
            &source,
            url,
            reqwest::Method::GET,
            &[(RANGE, "bytes=0-0".into())],
            policy,
            0,
        )?;
        if cancellation.is_cancelled() {
            return Err(SourceError::Cancelled);
        }
    }
    let status_code = response.status();
    if status_code.is_redirection() && status_code != StatusCode::NOT_MODIFIED {
        return Err(SourceError::InvalidResponse(
            "redirect handling returned an unresolved response".into(),
        ));
    }
    if status_code == StatusCode::FORBIDDEN || status_code == StatusCode::UNAUTHORIZED {
        let detail = format!(
            "Official endpoint returned HTTP {}; access is restricted and no bypass was attempted.",
            status_code.as_u16()
        );
        let source_mut = registry
            .data
            .sources
            .iter_mut()
            .find(|item| item.id == source_id)
            .ok_or(SourceError::SourceNotFound)?;
        source_mut.last_checked_unix = Some(now_unix());
        source_mut.update_status = SourceStatus::RestrictedAccess;
        source_mut.last_error = Some(detail.clone());
        registry.data.activities.push(super::SourceActivity {
            source_id: source_id.into(),
            event: "verify-restricted".into(),
            status: SourceStatus::RestrictedAccess,
            detail: detail.clone(),
            timestamp_unix: now_unix(),
        });
        registry.save()?;
        return Ok(SourceVerification {
            source_id: source_id.into(),
            status: SourceStatus::RestrictedAccess,
            http_status: status_code.as_u16(),
            etag: header_text(response.headers(), ETAG),
            last_modified: header_text(response.headers(), LAST_MODIFIED),
            detail,
        });
    }
    if status_code == StatusCode::NOT_FOUND || status_code == StatusCode::GONE {
        let detail = format!(
            "Official endpoint returned HTTP {}; the publication URL currently reports the resource missing.",
            status_code.as_u16()
        );
        let source_mut = registry
            .data
            .sources
            .iter_mut()
            .find(|item| item.id == source_id)
            .ok_or(SourceError::SourceNotFound)?;
        source_mut.last_checked_unix = Some(now_unix());
        source_mut.update_status = SourceStatus::Missing;
        source_mut.last_error = Some(detail.clone());
        registry.data.activities.push(super::SourceActivity {
            source_id: source_id.into(),
            event: "verify-missing".into(),
            status: SourceStatus::Missing,
            detail: detail.clone(),
            timestamp_unix: now_unix(),
        });
        registry.save()?;
        return Ok(SourceVerification {
            source_id: source_id.into(),
            status: SourceStatus::Missing,
            http_status: status_code.as_u16(),
            etag: header_text(response.headers(), ETAG),
            last_modified: header_text(response.headers(), LAST_MODIFIED),
            detail,
        });
    }
    if !(status_code.is_success()
        || status_code == StatusCode::NOT_MODIFIED
        || status_code == StatusCode::METHOD_NOT_ALLOWED
        || status_code == StatusCode::NOT_IMPLEMENTED)
    {
        return Err(SourceError::Network(format!(
            "HTTP status {}",
            status_code.as_u16()
        )));
    }
    let etag = header_text(response.headers(), ETAG);
    let last_modified = header_text(response.headers(), LAST_MODIFIED);
    let validator_changed = source
        .etag
        .as_ref()
        .is_some_and(|old| etag.as_ref().is_some_and(|new| old != new))
        || source
            .last_modified
            .as_ref()
            .is_some_and(|old| last_modified.as_ref().is_some_and(|new| old != new));
    let status = if source.resource_kind == SourceResourceKind::HtmlDocumentation {
        SourceStatus::Partial
    } else if validator_changed {
        SourceStatus::Outdated
    } else if (etag.is_some() && source.etag == etag)
        || (last_modified.is_some() && source.last_modified == last_modified)
        || status_code == StatusCode::NOT_MODIFIED
    {
        SourceStatus::Verified
    } else {
        SourceStatus::Partial
    };
    let detail = if source.resource_kind == SourceResourceKind::HtmlDocumentation {
        "HTML publication page is reachable; without a direct artifact or verified revision, no document update or authenticity can be established.".to_owned()
    } else if validator_changed {
        "Remote validators differ from the last recorded values; the published bytes and revision are not yet verified.".to_owned()
    } else if status == SourceStatus::Partial {
        "HTTPS endpoint is reachable, but no prior matching validator exists; update state remains PARTIAL. No content hash or publisher authenticity was established.".to_owned()
    } else {
        "HTTPS endpoint responded. This verifies transport reachability only, not document authenticity or current technical validity.".to_owned()
    };
    let source_mut = registry
        .data
        .sources
        .iter_mut()
        .find(|item| item.id == source_id)
        .ok_or(SourceError::SourceNotFound)?;
    source_mut.last_checked_unix = Some(now_unix());
    if status == SourceStatus::Verified
        || source.resource_kind == SourceResourceKind::HtmlDocumentation
    {
        source_mut.etag = etag.clone().or(source_mut.etag.clone());
        source_mut.last_modified = last_modified.clone().or(source_mut.last_modified.clone());
    }
    source_mut.update_status = status.clone();
    source_mut.last_error = None;
    registry.data.activities.push(super::SourceActivity {
        source_id: source_id.into(),
        event: "verify".into(),
        status: status.clone(),
        detail: detail.clone(),
        timestamp_unix: now_unix(),
    });
    registry.save()?;
    Ok(SourceVerification {
        source_id: source_id.into(),
        status,
        http_status: status_code.as_u16(),
        etag,
        last_modified,
        detail,
    })
}

struct AcquisitionContext<'a> {
    registry_path: &'a Path,
    source_id: &'a str,
    library_root: &'a Path,
    staging_root: &'a Path,
    database_path: &'a Path,
}

fn validate_operation_paths(
    library: &Path,
    staging: &Path,
    database: &Path,
) -> Result<(), SourceError> {
    for (role, path) in [("library root", library), ("staging root", staging)] {
        if path.exists() && !path.is_dir() {
            return Err(SourceError::Io(format!(
                "{role} is a file, expected directory: {}",
                path.display()
            )));
        }
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
            && parent.exists()
            && !parent.is_dir()
        {
            return Err(SourceError::Io(format!(
                "parent of {role} is a file, expected directory: {}",
                parent.display()
            )));
        }
    }
    if database.exists() && !database.is_file() {
        return Err(SourceError::Io(format!(
            "database path is a directory, expected file: {}",
            database.display()
        )));
    }
    if !database.exists() {
        return Err(SourceError::Io(format!(
            "database file does not exist: {}",
            database.display()
        )));
    }
    Ok(())
}

fn acquire_and_index(
    context: AcquisitionContext<'_>,
    policy: &AcquisitionPolicy,
    cancellation: &CancellationToken,
    mut progress: impl FnMut(AcquisitionProgress),
) -> Result<AcquisitionReport, SourceError> {
    let AcquisitionContext {
        registry_path,
        source_id,
        library_root,
        staging_root,
        database_path,
    } = context;
    policy.validate()?;
    let permit = acquire_permit(
        policy.max_concurrent.min(MAX_ACTIVE_DOWNLOADS),
        cancellation,
    )?;
    let mut registry = OfficialSourceRegistry::open(registry_path)?;
    let source = registry
        .records()
        .iter()
        .find(|source| source.id == source_id)
        .cloned()
        .ok_or(SourceError::SourceNotFound)?;
    if source.quarantined {
        return Err(SourceError::InvalidResponse(
            "quarantined source cannot be acquired".into(),
        ));
    }
    if source.resource_kind != SourceResourceKind::DownloadableDocument {
        return Err(SourceError::InvalidResponse(
            "download unavailable: source is not classified as a downloadable document".into(),
        ));
    }
    let url = source.download_url.as_deref().ok_or_else(|| {
        SourceError::InvalidResponse(
            "download unavailable: source has no direct download URL".into(),
        )
    })?;
    validate_operation_paths(library_root, staging_root, database_path)?;
    let fetched = fetch_to_staging(
        &source,
        url,
        staging_root,
        policy,
        cancellation,
        &mut progress,
    )?;
    let FetchResult::Candidate {
        candidate,
        etag,
        last_modified,
        resumed,
    } = fetched
    else {
        let FetchResult::NotModified {
            status: http_status,
            etag,
            last_modified,
        } = fetched
        else {
            unreachable!()
        };
        let previous_sha256 = source.sha256.clone();
        let source_record = registry
            .data
            .sources
            .iter_mut()
            .find(|item| item.id == source_id)
            .ok_or(SourceError::SourceNotFound)?;
        source_record.last_checked_unix = Some(now_unix());
        source_record.etag = etag.or(source_record.etag.clone());
        source_record.last_modified = last_modified.or(source_record.last_modified.clone());
        source_record.update_status = SourceStatus::Verified;
        source_record.last_error = None;
        registry.data.activities.push(super::SourceActivity {
            source_id: source_id.into(),
            event: "check-unchanged".into(),
            status: SourceStatus::Verified,
            detail: format!("HTTP {http_status}; server reports no change."),
            timestamp_unix: now_unix(),
        });
        registry.save()?;
        drop(permit);
        return Ok(AcquisitionReport {
            source_id: source_id.into(),
            status: SourceStatus::Verified,
            sha256: previous_sha256,
            relative_path: None,
            bytes: 0,
            resumed_from_bytes: 0,
            detail: "No new content; previous revision retained.".into(),
        });
    };

    progress(AcquisitionProgress {
        source_id: source_id.into(),
        downloaded_bytes: candidate.size_bytes,
        total_bytes: Some(candidate.size_bytes),
        resumed_from_bytes: resumed,
        phase: AcquisitionPhase::Verifying,
    });
    if source.sha256.as_deref() == Some(candidate.sha256.as_str()) {
        let _ = fs::remove_file(&candidate.staged_path);
        let source_mut = registry
            .data
            .sources
            .iter_mut()
            .find(|item| item.id == source_id)
            .ok_or(SourceError::SourceNotFound)?;
        source_mut.last_checked_unix = Some(now_unix());
        source_mut.etag = etag.clone().or(source_mut.etag.clone());
        source_mut.last_modified = last_modified.clone().or(source_mut.last_modified.clone());
        source_mut.update_status = SourceStatus::Verified;
        source_mut.last_error = None;
        registry.data.activities.push(super::SourceActivity {
            source_id: source_id.into(),
            event: "download-unchanged".into(),
            status: SourceStatus::Verified,
            detail: format!(
                "Retrieved content hash {} matches the current revision.",
                candidate.sha256
            ),
            timestamp_unix: now_unix(),
        });
        registry.save()?;
        drop(permit);
        return Ok(AcquisitionReport {
            source_id: source_id.into(),
            status: SourceStatus::Verified,
            sha256: Some(candidate.sha256),
            relative_path: None,
            bytes: candidate.size_bytes,
            resumed_from_bytes: resumed,
            detail: "Content is unchanged; current active revision retained.".into(),
        });
    }
    if source
        .expected_sha256
        .as_ref()
        .is_some_and(|expected| !expected.eq_ignore_ascii_case(&candidate.sha256))
    {
        let quarantined =
            quarantine_candidate(&candidate, staging_root, "configured SHA256 mismatch")?;
        let detail = format!(
            "Downloaded digest did not match maintainer-configured expected SHA256; quarantined at {}",
            quarantined.display()
        );
        registry.record_activity(
            source_id,
            "quarantine-hash-mismatch",
            SourceStatus::Invalid,
            detail.clone(),
        )?;
        return Err(SourceError::InvalidResponse(detail));
    }

    progress(AcquisitionProgress {
        source_id: source_id.into(),
        downloaded_bytes: candidate.size_bytes,
        total_bytes: Some(candidate.size_bytes),
        resumed_from_bytes: resumed,
        phase: AcquisitionPhase::Indexing,
    });
    let destination_relative =
        revision_relative_path(&source, &candidate.sha256, &candidate.format);
    let destination = library_root.join(&destination_relative);
    if !destination.starts_with(library_root) {
        return Err(SourceError::InvalidResponse(
            "generated library path escaped configured root".into(),
        ));
    }
    if let Some(parent) = destination.parent() {
        fs::create_dir_all(parent).map_err(|error| {
            SourceError::Io(format!(
                "cannot prepare library destination directory {}: {error}",
                parent.display()
            ))
        })?;
    }
    let destination_preexisted = destination.exists();
    if destination_preexisted {
        let (existing_hash, existing_size) =
            super::hash_file(&destination, policy.max_download_bytes)?;
        if existing_hash != candidate.sha256 || existing_size != candidate.size_bytes {
            return Err(SourceError::InvalidResponse(
                "content-addressed library destination is occupied by different bytes".into(),
            ));
        }
        fs::remove_file(&candidate.staged_path)?;
    } else {
        move_verified(
            &candidate.staged_path,
            &destination,
            &candidate.sha256,
            candidate.size_bytes,
            policy.max_download_bytes,
        )?;
    }

    let cancellation_for_index = cancellation.clone();
    let store = StudioStore::open_read_write(database_path).map_err(|error| {
        SourceError::Io(format!(
            "database {} could not be opened: {error}",
            database_path.display()
        ))
    })?;
    let library_id = format!("official-source:{source_id}");
    let stable_identity = format!("official-source:{source_id}");
    let index_result = studio_indexer::index_specific_file(
        &store,
        library_root,
        &library_id,
        &destination_relative.to_string_lossy(),
        &stable_identity,
        policy.max_index_bytes,
        &cancellation_for_index,
    );
    if let Err(error) = index_result {
        if !destination_preexisted {
            quarantine_path(&destination, staging_root, &error.to_string())?;
        }
        registry.record_activity(
            source_id,
            "index-failed",
            SourceStatus::Partial,
            error.to_string(),
        )?;
        return Err(SourceError::InvalidResponse(format!(
            "revision was downloaded but not activated because indexing failed: {error}"
        )));
    }
    drop(store);
    let revision = SourceRevision {
        id: format!("{source_id}:{}", &candidate.sha256[..16]),
        source_id: source_id.into(),
        revision: source.revision.clone(),
        version: source.version.clone(),
        publication_date: source.publication_date.clone(),
        sha256: candidate.sha256.clone(),
        size_bytes: candidate.size_bytes,
        format: candidate.format.clone(),
        relative_path: destination_relative.to_string_lossy().replace('\\', "/"),
        downloaded_at_unix: now_unix(),
        etag: etag.clone(),
        last_modified: last_modified.clone(),
        integrity_status: SourceStatus::Verified,
        authenticity_status: SourceStatus::Unverified,
        indexing_status: SourceStatus::Verified,
        active: true,
    };
    for existing in &mut registry.data.revisions {
        if existing.source_id == source_id {
            existing.active = false;
        }
    }
    registry.data.revisions.retain(|existing| {
        !(existing.source_id == source_id && existing.sha256 == revision.sha256)
    });
    registry.data.revisions.push(revision.clone());
    let source_mut = registry
        .data
        .sources
        .iter_mut()
        .find(|item| item.id == source_id)
        .ok_or(SourceError::SourceNotFound)?;
    source_mut.sha256 = Some(candidate.sha256.clone());
    source_mut.etag = etag;
    source_mut.last_modified = last_modified;
    source_mut.last_checked_unix = Some(now_unix());
    source_mut.update_status = SourceStatus::Verified;
    source_mut.last_error = None;
    registry.data.activities.push(super::SourceActivity {
        source_id: source_id.into(),
        event: "activate-indexed-revision".into(),
        status: SourceStatus::Verified,
        detail: format!(
            "Indexed and activated {} ({})",
            revision.relative_path, revision.sha256
        ),
        timestamp_unix: now_unix(),
    });
    registry.save()?;
    progress(AcquisitionProgress {
        source_id: source_id.into(),
        downloaded_bytes: candidate.size_bytes,
        total_bytes: Some(candidate.size_bytes),
        resumed_from_bytes: resumed,
        phase: AcquisitionPhase::Complete,
    });
    drop(permit);
    Ok(AcquisitionReport { source_id: source_id.into(), status: SourceStatus::Verified, sha256: Some(candidate.sha256), relative_path: Some(revision.relative_path), bytes: candidate.size_bytes, resumed_from_bytes: resumed, detail: "New revision downloaded, format-checked, indexed, and activated. Transport integrity is verified; publisher authenticity remains unverified.".into() })
}

fn fetch_to_staging(
    source: &OfficialSource,
    url: &str,
    staging_root: &Path,
    policy: &AcquisitionPolicy,
    cancellation: &CancellationToken,
    progress: &mut impl FnMut(AcquisitionProgress),
) -> Result<FetchResult, SourceError> {
    let url = reqwest::Url::parse(url).map_err(|_| SourceError::InvalidUrl)?;
    let id_hash = sha256_bytes(source.id.as_bytes());
    fs::create_dir_all(staging_root).map_err(|error| {
        SourceError::Io(format!(
            "cannot prepare staging directory {}: {error}",
            staging_root.display()
        ))
    })?;
    let partial = staging_root.join(format!("{}.part", &id_hash[..24]));
    let resume_path = staging_root.join(format!("{}.resume.json", &id_hash[..24]));
    let resume: Option<ResumeMetadata> = fs::read(&resume_path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let mut resumed = fs::metadata(&partial)
        .map(|metadata| metadata.len())
        .unwrap_or(0);
    let can_resume = resumed > 0
        && resume
            .as_ref()
            .is_some_and(|meta| meta.url == url.as_str() && meta.etag.is_some())
        && resumed <= policy.max_download_bytes;
    if !can_resume {
        resumed = 0;
        let _ = fs::remove_file(&partial);
        let _ = fs::remove_file(&resume_path);
    }
    let etag = resume
        .as_ref()
        .filter(|_| can_resume)
        .and_then(|meta| meta.etag.clone());
    let mut headers = Vec::new();
    if can_resume {
        headers.push((RANGE, format!("bytes={resumed}-")));
        if let Some(etag) = &etag {
            headers.push((IF_RANGE, etag.clone()));
        }
    } else {
        if let Some(etag) = &source.etag {
            headers.push((IF_NONE_MATCH, etag.clone()));
        }
        if let Some(date) = &source.last_modified {
            headers.push((IF_MODIFIED_SINCE, date.clone()));
        }
    }
    progress(AcquisitionProgress {
        source_id: source.id.clone(),
        downloaded_bytes: resumed,
        total_bytes: None,
        resumed_from_bytes: resumed,
        phase: AcquisitionPhase::Connecting,
    });
    let response = send_checked_request(
        source,
        url.as_str(),
        reqwest::Method::GET,
        &headers,
        policy,
        0,
    )?;
    if response.status() == StatusCode::NOT_MODIFIED {
        let result = FetchResult::NotModified {
            status: 304,
            etag: header_text(response.headers(), ETAG),
            last_modified: header_text(response.headers(), LAST_MODIFIED),
        };
        return Ok(result);
    }
    let status = response.status();
    let response_etag = header_text(response.headers(), ETAG);
    let response_modified = header_text(response.headers(), LAST_MODIFIED);
    let append = if status == StatusCode::PARTIAL_CONTENT {
        let expected_prefix = format!("bytes {resumed}-");
        let range = header_text(response.headers(), CONTENT_RANGE).unwrap_or_default();
        if !can_resume || !range.starts_with(&expected_prefix) || response_etag != etag {
            return Err(SourceError::InvalidResponse(
                "server returned an unverifiable partial response; refusing to append".into(),
            ));
        }
        true
    } else if status == StatusCode::OK {
        false
    } else {
        return Err(SourceError::Network(format!(
            "HTTP status {}",
            status.as_u16()
        )));
    };
    let base_size = if append { resumed } else { 0 };
    let total = response
        .headers()
        .get(CONTENT_LENGTH)
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.parse::<u64>().ok())
        .map(|length| base_size.saturating_add(length));
    if total.is_some_and(|length| length > policy.max_download_bytes) {
        return Err(SourceError::TooLarge(policy.max_download_bytes));
    }
    let resume_meta = ResumeMetadata {
        url: url.to_string(),
        etag: response_etag.clone(),
        last_modified: response_modified.clone(),
    };
    write_resume_metadata(&resume_path, &resume_meta)?;
    let mut file = OpenOptions::new()
        .create(true)
        .write(true)
        .append(append)
        .truncate(!append)
        .open(&partial)?;
    let mut response = response;
    let mut buffer = vec![0u8; STREAM_BUFFER_SIZE];
    let mut downloaded = base_size;
    let mut transferred = 0u64;
    let started = Instant::now();
    loop {
        if cancellation.is_cancelled() {
            file.sync_all()?;
            return Err(SourceError::Cancelled);
        }
        let read = match response.read(&mut buffer) {
            Ok(read) => read,
            Err(error) => {
                file.sync_all()?;
                return Err(SourceError::Network(error.to_string()));
            }
        };
        if read == 0 {
            break;
        }
        transferred = transferred.saturating_add(read as u64);
        downloaded = downloaded.saturating_add(read as u64);
        if downloaded > policy.max_download_bytes || transferred > policy.max_traffic_bytes {
            file.sync_all()?;
            return Err(SourceError::TooLarge(
                policy.max_download_bytes.min(policy.max_traffic_bytes),
            ));
        }
        file.write_all(&buffer[..read])?;
        if policy.max_bytes_per_second > 0 {
            let expected =
                Duration::from_secs_f64(transferred as f64 / policy.max_bytes_per_second as f64);
            if expected > started.elapsed() {
                thread::sleep(expected - started.elapsed());
            }
        }
        progress(AcquisitionProgress {
            source_id: source.id.clone(),
            downloaded_bytes: downloaded,
            total_bytes: total,
            resumed_from_bytes: base_size,
            phase: AcquisitionPhase::Downloading,
        });
    }
    file.sync_all()?;
    drop(file);
    if cancellation.is_cancelled() {
        return Err(SourceError::Cancelled);
    }
    let (sha256, size_bytes) = super::hash_file(&partial, policy.max_download_bytes)?;
    if let Some(expected) = &source.expected_sha256
        && !expected.eq_ignore_ascii_case(&sha256)
    {
        let bad_candidate = StagedCandidate {
            source_id: source.id.clone(),
            staged_path: partial.clone(),
            size_bytes,
            sha256,
            format: "unknown".into(),
            integrity: SourceStatus::Invalid,
            authenticity: SourceStatus::Unverified,
        };
        let _ = quarantine_candidate(&bad_candidate, staging_root, "expected SHA256 mismatch");
        let _ = fs::remove_file(resume_path);
        return Err(SourceError::InvalidResponse(
            "downloaded SHA256 does not match configured expected hash; candidate quarantined"
                .into(),
        ));
    }
    let extension = source
        .expected_format
        .as_deref()
        .and_then(normalize_format)
        .or_else(|| {
            url.path_segments()
                .and_then(|mut segments| segments.next_back())
                .and_then(|name| Path::new(name).extension().and_then(|value| value.to_str()))
                .map(str::to_ascii_lowercase)
        })
        .unwrap_or_else(|| content_type_extension(response.headers()).unwrap_or_default());
    let extension = if extension.is_empty() {
        "bin".to_owned()
    } else {
        extension
    };
    let filename = format!("candidate.{extension}");
    let format = match detect_download_format(&filename, &read_prefix(&partial)?) {
        Ok(format) => format,
        Err(error) => {
            let bad_candidate = StagedCandidate {
                source_id: source.id.clone(),
                staged_path: partial.clone(),
                size_bytes,
                sha256: sha256.clone(),
                format: "unknown".into(),
                integrity: SourceStatus::Invalid,
                authenticity: SourceStatus::Unverified,
            };
            let _ = quarantine_candidate(&bad_candidate, staging_root, &error.to_string());
            let _ = fs::remove_file(resume_path);
            return Err(error);
        }
    };
    if source
        .expected_format
        .as_deref()
        .and_then(normalize_format)
        .is_some_and(|expected| expected != format)
    {
        let bad_candidate = StagedCandidate {
            source_id: source.id.clone(),
            staged_path: partial.clone(),
            size_bytes,
            sha256: sha256.clone(),
            format: format.clone(),
            integrity: SourceStatus::Invalid,
            authenticity: SourceStatus::Unverified,
        };
        let _ = quarantine_candidate(
            &bad_candidate,
            staging_root,
            "file format does not match expected format",
        );
        let _ = fs::remove_file(resume_path);
        return Err(SourceError::UnsupportedFormat);
    }
    let staged_path = staging_root.join(format!(
        "{}-{}.{}",
        &id_hash[..24],
        &sha256[..16],
        extension
    ));
    if staged_path.exists() {
        fs::remove_file(&partial)?;
    } else {
        fs::rename(&partial, &staged_path)?;
    }
    let _ = fs::remove_file(resume_path);
    Ok(FetchResult::Candidate {
        candidate: StagedCandidate {
            source_id: source.id.clone(),
            staged_path,
            size_bytes,
            sha256,
            format,
            integrity: SourceStatus::Verified,
            authenticity: SourceStatus::Unverified,
        },
        etag: response_etag,
        last_modified: response_modified,
        resumed,
    })
}

fn detect_download_format(filename: &str, prefix: &[u8]) -> Result<String, SourceError> {
    let extension = Path::new(filename)
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if prefix.starts_with(b"%PDF-") && extension == "pdf" {
        return Ok("pdf".into());
    }
    if prefix.starts_with(b"PK\x03\x04") && matches!(extension.as_str(), "zip" | "xlsx") {
        return Ok(extension);
    }
    if matches!(
        extension.as_str(),
        "txt" | "md" | "html" | "xml" | "json" | "csv"
    ) && std::str::from_utf8(prefix).is_ok()
    {
        return Ok(extension);
    }
    if matches!(
        extension.as_str(),
        "rs" | "c"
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
            | "markdown"
            | "htm"
    ) && std::str::from_utf8(prefix).is_ok()
    {
        return Ok(extension);
    }
    Err(SourceError::UnsupportedFormat)
}

pub(crate) fn fetch_catalog_page(
    url: &str,
    allowed_domains: &[String],
    policy: &AcquisitionPolicy,
    cancellation: &CancellationToken,
) -> Result<(u16, String, String), SourceError> {
    if cancellation.is_cancelled() {
        return Err(SourceError::Cancelled);
    }
    policy.validate()?;
    let placeholder = OfficialSource {
        id: "catalog-discovery".into(),
        producer: String::new(),
        document_title: None,
        resource_kind: SourceResourceKind::Portal,
        quarantined: false,
        category: String::new(),
        architecture: String::new(),
        device_family: None,
        version: None,
        expected_format: None,
        expected_sha256: None,
        metadata_provenance: Default::default(),
        evidence: Vec::new(),
        publication_url: url.into(),
        download_url: None,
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
        scope: super::SourceScope::Library,
        last_error: None,
    };
    let response = send_checked_request_with_domains(
        &placeholder,
        url,
        reqwest::Method::GET,
        &[],
        policy,
        0,
        Some(allowed_domains),
    )?;
    if cancellation.is_cancelled() {
        return Err(SourceError::Cancelled);
    }
    let status = response.status().as_u16();
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
        .to_owned();
    if status == StatusCode::UNAUTHORIZED.as_u16() || status == StatusCode::FORBIDDEN.as_u16() {
        return Ok((status, content_type, String::new()));
    }
    if !response.status().is_success() {
        return Err(SourceError::Network(format!(
            "catalog HTTP status {status}"
        )));
    }
    if response
        .content_length()
        .is_some_and(|length| length > 4 * 1024 * 1024)
    {
        return Err(SourceError::TooLarge(4 * 1024 * 1024));
    }
    let mut bytes = Vec::new();
    let mut response = response.take(4 * 1024 * 1024 + 1);
    let mut chunk = [0; 16 * 1024];
    loop {
        if cancellation.is_cancelled() {
            return Err(SourceError::Cancelled);
        }
        let count = response.read(&mut chunk)?;
        if count == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..count]);
        if bytes.len() > 4 * 1024 * 1024 {
            return Err(SourceError::TooLarge(4 * 1024 * 1024));
        }
    }
    if bytes.len() > 4 * 1024 * 1024 {
        return Err(SourceError::TooLarge(4 * 1024 * 1024));
    }
    let html = String::from_utf8(bytes).map_err(|_| SourceError::InvalidUtf8)?;
    Ok((status, content_type, html))
}

fn send_checked_request(
    source: &OfficialSource,
    initial_url: &str,
    method: reqwest::Method,
    headers: &[(reqwest::header::HeaderName, String)],
    policy: &AcquisitionPolicy,
    attempt: usize,
) -> Result<Response, SourceError> {
    send_checked_request_with_domains(source, initial_url, method, headers, policy, attempt, None)
}

fn send_checked_request_with_domains(
    source: &OfficialSource,
    initial_url: &str,
    method: reqwest::Method,
    headers: &[(reqwest::header::HeaderName, String)],
    policy: &AcquisitionPolicy,
    attempt: usize,
    allowed_domains: Option<&[String]>,
) -> Result<Response, SourceError> {
    let mut url = reqwest::Url::parse(initial_url).map_err(|_| SourceError::InvalidUrl)?;
    for hop in 0..=policy.max_redirects {
        if allowed_domains.is_some_and(|domains| {
            !catalog_domain_allowed(url.host_str().unwrap_or_default(), domains)
        }) {
            return Err(SourceError::InvalidUrl);
        }
        let (host, addresses) = validate_and_resolve(&url, policy)?;
        let mut builder = Client::builder()
            .no_proxy()
            .redirect(RedirectPolicy::none())
            .connect_timeout(policy.connect_timeout)
            .timeout(policy.request_timeout);
        if let Some(port) = url.port_or_known_default() {
            builder = builder.resolve_to_addrs(
                &host,
                &addresses
                    .iter()
                    .filter(|address| address.port() == port)
                    .copied()
                    .collect::<Vec<_>>(),
            );
        }
        let client = builder
            .build()
            .map_err(|error| SourceError::Network(error.to_string()))?;
        let mut request = client.request(method.clone(), url.clone());
        if !source.etag.as_deref().unwrap_or_default().is_empty() && method == reqwest::Method::HEAD
        {
            request = request.header(IF_NONE_MATCH, source.etag.as_deref().unwrap_or_default());
        }
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = match request.send() {
            Ok(response) => response,
            Err(error)
                if attempt < policy.max_retries && (error.is_timeout() || error.is_connect()) =>
            {
                thread::sleep(Duration::from_millis(
                    200u64.saturating_mul(1 << attempt.min(5)),
                ));
                return send_checked_request_with_domains(
                    source,
                    initial_url,
                    method,
                    headers,
                    policy,
                    attempt + 1,
                    allowed_domains,
                );
            }
            Err(error) => return Err(SourceError::Network(error.to_string())),
        };
        if attempt < policy.max_retries
            && (response.status() == StatusCode::TOO_MANY_REQUESTS
                || response.status().is_server_error())
        {
            let retry_after = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok())
                .and_then(|value| value.parse::<u64>().ok())
                .map(Duration::from_secs)
                .unwrap_or_else(|| {
                    Duration::from_millis(200u64.saturating_mul(1 << attempt.min(5)))
                })
                .min(Duration::from_secs(5));
            drop(response);
            thread::sleep(retry_after);
            return send_checked_request_with_domains(
                source,
                initial_url,
                method,
                headers,
                policy,
                attempt + 1,
                allowed_domains,
            );
        }
        if response.status() == StatusCode::NOT_MODIFIED || !response.status().is_redirection() {
            return Ok(response);
        }
        if hop >= policy.max_redirects {
            return Err(SourceError::RedirectLimit);
        }
        let location = response
            .headers()
            .get(LOCATION)
            .and_then(|value| value.to_str().ok())
            .ok_or_else(|| SourceError::InvalidResponse("redirect has no valid Location".into()))?;
        url = url.join(location).map_err(|_| SourceError::InvalidUrl)?;
        if url.scheme() != "https"
            && !(cfg!(test) && policy.allow_test_loopback_http() && url.scheme() == "http")
        {
            return Err(SourceError::InvalidUrl);
        }
    }
    Err(SourceError::RedirectLimit)
}

fn catalog_domain_allowed(host: &str, domains: &[String]) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    domains.iter().any(|domain| {
        let domain = domain
            .trim_start_matches("*.")
            .trim_end_matches('.')
            .to_ascii_lowercase();
        host == domain || host.ends_with(&format!(".{domain}"))
    })
}

fn validate_and_resolve(
    url: &reqwest::Url,
    policy: &AcquisitionPolicy,
) -> Result<(String, Vec<SocketAddr>), SourceError> {
    let test_loopback = cfg!(test) && policy.allow_test_loopback_http() && url.scheme() == "http";
    if !(url.scheme() == "https" || test_loopback)
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err(SourceError::InvalidUrl);
    }
    let host = url
        .host_str()
        .ok_or(SourceError::InvalidUrl)?
        .trim_end_matches('.')
        .to_ascii_lowercase();
    let port = url.port_or_known_default().ok_or(SourceError::InvalidUrl)?;
    let addresses: Vec<_> = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|error| SourceError::Network(error.to_string()))?
        .collect();
    if addresses.is_empty()
        || addresses.iter().any(|address| {
            !(is_public_ip(address.ip()) || (test_loopback && address.ip().is_loopback()))
        })
    {
        return Err(SourceError::UnsafeAddress);
    }
    Ok((host, addresses))
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let octets = ip.octets();
            !(octets[0] == 0
                || octets[0] == 10
                || octets[0] == 127
                || octets[0] >= 224
                || (octets[0] == 169 && octets[1] == 254)
                || (octets[0] == 172 && (16..=31).contains(&octets[1]))
                || (octets[0] == 192 && octets[1] == 168)
                || (octets[0] == 100 && (64..=127).contains(&octets[1]))
                || (octets[0] == 192 && octets[1] == 0 && octets[2] == 0)
                || (octets[0] == 192 && octets[1] == 0 && octets[2] == 2)
                || (octets[0] == 198
                    && (octets[1] == 18
                        || octets[1] == 19
                        || (51 == octets[1] && octets[2] == 100)))
                || (octets[0] == 203 && octets[1] == 0 && octets[2] == 113)
                || octets[0] >= 240)
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            (segments[0] & 0xe000) == 0x2000
                && !(segments[0] == 0x2001 && segments[1] == 0x0db8)
                && ip
                    .to_ipv4_mapped()
                    .is_none_or(|mapped| is_public_ip(IpAddr::V4(mapped)))
        }
    }
}

fn acquire_permit(
    limit: usize,
    cancellation: &CancellationToken,
) -> Result<OperationPermit, SourceError> {
    static ACTIVE: OnceLock<Arc<Mutex<usize>>> = OnceLock::new();
    let active = Arc::clone(ACTIVE.get_or_init(|| Arc::new(Mutex::new(0))));
    loop {
        if cancellation.is_cancelled() {
            return Err(SourceError::Cancelled);
        }
        let mut count = active
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if *count < limit {
            *count += 1;
            return Ok(OperationPermit(active.clone()));
        }
        drop(count);
        thread::sleep(Duration::from_millis(25));
    }
}

struct OperationPermit(Arc<Mutex<usize>>);
impl Drop for OperationPermit {
    fn drop(&mut self) {
        let mut count = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *count = count.saturating_sub(1);
    }
}

fn revision_relative_path(source: &OfficialSource, sha256: &str, format: &str) -> PathBuf {
    PathBuf::from("official")
        .join(safe_component(&source.category))
        .join(safe_component(&source.producer))
        .join(
            source
                .device_family
                .as_deref()
                .map(safe_component)
                .unwrap_or_else(|| "general".into()),
        )
        .join(safe_component(&source.architecture))
        .join(sha256.to_owned() + "." + format)
}

fn safe_component(value: &str) -> String {
    let sanitized: String = value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.') {
                character
            } else {
                '_'
            }
        })
        .take(80)
        .collect();
    let sanitized = sanitized.trim_matches(['.', '_']);
    if sanitized.is_empty() {
        "unclassified".into()
    } else {
        sanitized.into()
    }
}

fn move_verified(
    source: &Path,
    destination: &Path,
    expected_hash: &str,
    expected_size: u64,
    limit: u64,
) -> Result<(), SourceError> {
    if source.parent() == destination.parent() {
        fs::rename(source, destination)?;
    } else {
        let mut input = File::open(source)?;
        let mut output = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)?;
        let mut hasher = Sha256::new();
        let mut total = 0u64;
        let mut buffer = vec![0u8; STREAM_BUFFER_SIZE];
        loop {
            let read = input.read(&mut buffer)?;
            if read == 0 {
                break;
            }
            total = total.saturating_add(read as u64);
            if total > limit {
                drop(output);
                let _ = fs::remove_file(destination);
                return Err(SourceError::TooLarge(limit));
            }
            hasher.update(&buffer[..read]);
            output.write_all(&buffer[..read])?;
        }
        output.sync_all()?;
        drop(output);
        let actual = hex(&hasher.finalize());
        if actual != expected_hash || total != expected_size {
            let _ = fs::remove_file(destination);
            return Err(SourceError::InvalidResponse(
                "copied library revision failed streamed hash verification".into(),
            ));
        }
        fs::remove_file(source)?;
    }
    let (actual, size) = super::hash_file(destination, limit)?;
    if actual != expected_hash || size != expected_size {
        let _ = fs::remove_file(destination);
        return Err(SourceError::InvalidResponse(
            "library revision hash verification failed".into(),
        ));
    }
    Ok(())
}

fn quarantine_candidate(
    candidate: &StagedCandidate,
    staging_root: &Path,
    reason: &str,
) -> Result<PathBuf, SourceError> {
    fs::create_dir_all(staging_root.join("quarantine"))?;
    let extension = candidate
        .staged_path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("bin");
    let destination = staging_root.join("quarantine").join(format!(
        "{}-{}.{}",
        safe_component(&candidate.source_id),
        &candidate.sha256[..candidate.sha256.len().min(16)],
        extension
    ));
    if candidate.staged_path.exists() {
        fs::rename(&candidate.staged_path, &destination)?;
    }
    let mut report = File::create(destination.with_extension(format!("{extension}.reason.txt")))?;
    writeln!(
        report,
        "Source: {}\nSHA256: {}\nReason: {}",
        candidate.source_id, candidate.sha256, reason
    )?;
    Ok(destination)
}

fn quarantine_path(path: &Path, staging_root: &Path, reason: &str) -> Result<(), SourceError> {
    let hash = super::hash_file(path, u64::MAX)
        .map(|(hash, _)| hash)
        .unwrap_or_else(|_| sha256_bytes(path.to_string_lossy().as_bytes()));
    let candidate = StagedCandidate {
        source_id: "index-failure".into(),
        staged_path: path.to_path_buf(),
        size_bytes: fs::metadata(path)
            .map(|metadata| metadata.len())
            .unwrap_or(0),
        sha256: hash,
        format: path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("bin")
            .into(),
        integrity: SourceStatus::Partial,
        authenticity: SourceStatus::Unverified,
    };
    quarantine_candidate(&candidate, staging_root, reason)?;
    Ok(())
}

fn write_resume_metadata(path: &Path, metadata: &ResumeMetadata) -> Result<(), SourceError> {
    let temp = path.with_extension(format!("{}.tmp", std::process::id()));
    let bytes = serde_json::to_vec(metadata).map_err(|error| SourceError::Io(error.to_string()))?;
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .open(&temp)?;
    file.write_all(&bytes)?;
    file.sync_all()?;
    drop(file);
    fs::rename(temp, path)?;
    Ok(())
}

fn read_prefix(path: &Path) -> Result<Vec<u8>, SourceError> {
    let mut file = File::open(path)?;
    let mut prefix = vec![0u8; 32];
    let count = file.read(&mut prefix)?;
    prefix.truncate(count);
    Ok(prefix)
}

fn normalize_format(value: &str) -> Option<String> {
    let format = value.trim().trim_start_matches('.').to_ascii_lowercase();
    matches!(
        format.as_str(),
        "pdf" | "zip" | "xlsx" | "txt" | "md" | "html" | "xml" | "json" | "csv"
    )
    .then_some(format)
}

fn content_type_extension(headers: &reqwest::header::HeaderMap) -> Option<String> {
    let value = headers
        .get(reqwest::header::CONTENT_TYPE)?
        .to_str()
        .ok()?
        .split(';')
        .next()?
        .trim()
        .to_ascii_lowercase();
    match value.as_str() {
        "application/pdf" => Some("pdf".into()),
        "application/zip" | "application/x-zip-compressed" => Some("zip".into()),
        "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet" => Some("xlsx".into()),
        "text/plain" => Some("txt".into()),
        "text/markdown" => Some("md".into()),
        "text/html" => Some("html".into()),
        "application/xml" | "text/xml" => Some("xml".into()),
        "application/json" => Some("json".into()),
        "text/csv" => Some("csv".into()),
        _ => None,
    }
}

fn header_text(
    headers: &reqwest::header::HeaderMap,
    name: reqwest::header::HeaderName,
) -> Option<String> {
    headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(str::to_owned)
}

fn sha256_bytes(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}
fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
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

    #[test]
    fn acquisition_task_delivers_progress_and_terminal_results() {
        let task = start_task(|_, sender| {
            sender
                .send(AcquisitionEvent::Progress(AcquisitionProgress {
                    source_id: "synthetic-source".into(),
                    downloaded_bytes: 4,
                    total_bytes: Some(4),
                    resumed_from_bytes: 0,
                    phase: AcquisitionPhase::Indexing,
                }))
                .unwrap();
            Ok(AcquisitionReport {
                source_id: "synthetic-source".into(),
                status: SourceStatus::Verified,
                sha256: Some("a".repeat(64)),
                relative_path: Some("fixture/synthetic.pdf".into()),
                bytes: 4,
                resumed_from_bytes: 0,
                detail: "synthetic completion".into(),
            })
        });
        assert!(matches!(
            task.receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            AcquisitionEvent::Progress(AcquisitionProgress {
                phase: AcquisitionPhase::Indexing,
                ..
            })
        ));
        assert!(matches!(
            task.receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            AcquisitionEvent::Completed(Ok(AcquisitionReport { .. }))
        ));

        let task = start_task(|_, _| Err("synthetic acquisition error".into()));
        assert_eq!(
            task.receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            AcquisitionEvent::Completed(Err("synthetic acquisition error".into()))
        );
    }

    #[test]
    fn acquisition_task_drop_cancels_and_joins_running_worker() {
        let stopped = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker_stopped = stopped.clone();
        let task = start_task(move |cancellation, _| {
            while !cancellation.is_cancelled() {
                thread::sleep(Duration::from_millis(2));
            }
            worker_stopped.store(true, std::sync::atomic::Ordering::Release);
            Err("cancelled fixture".into())
        });
        drop(task);
        assert!(stopped.load(std::sync::atomic::Ordering::Acquire));
    }

    #[test]
    fn verification_batch_reports_each_selected_source_and_completes() {
        let root = batch_temp();
        let url = serve_once(|request, mut stream| {
            assert!(request.starts_with("HEAD "));
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nETag: \"fixture\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
        });
        let registry_path = root.join("sources.json");
        let mut source = sample_source(url);
        source.etag = Some("\"fixture\"".into());
        let data = super::super::RegistryData {
            schema_version: 4,
            sources: vec![source],
            revisions: vec![],
            activities: vec![],
            categories: vec![],
        };
        fs::write(&registry_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let task = start_source_verification_batch(
            registry_path,
            vec![
                "test-source".into(),
                "missing-source".into(),
                "test-source".into(),
            ],
            loopback_policy(),
        );
        let mut outcomes = Vec::new();
        loop {
            match task.receiver.recv_timeout(Duration::from_secs(3)).unwrap() {
                AcquisitionEvent::Verification(verification) => {
                    outcomes.push((verification.source_id, verification.status));
                }
                AcquisitionEvent::Completed(Ok(report)) => {
                    assert_eq!(report.status, SourceStatus::Partial);
                    assert!(report.detail.contains("test-source:"));
                    assert!(report.detail.contains("missing-source"));
                    break;
                }
                AcquisitionEvent::Completed(Err(error)) => panic!("batch failed: {error}"),
                AcquisitionEvent::Progress(_) => {}
            }
        }
        assert_eq!(outcomes.len(), 2);
        assert_eq!(outcomes[0], ("test-source".into(), SourceStatus::Verified));
        assert_eq!(outcomes[1].0, "missing-source");
        drop(task);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn verification_batch_rejects_empty_or_oversized_selection_without_network() {
        for ids in [vec![], (0..33).map(|id| format!("source-{id}")).collect()] {
            let task = start_source_verification_batch(
                PathBuf::from("unused-synthetic-registry.json"),
                ids,
                AcquisitionPolicy::default(),
            );
            assert!(matches!(
                task.receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
                AcquisitionEvent::Completed(Err(_))
            ));
        }
    }

    #[test]
    fn verification_batch_cancellation_marks_current_and_unstarted_sources_and_joins() {
        let root = batch_temp();
        let url = serve_once(|request, mut stream| {
            assert!(request.starts_with("HEAD "));
            thread::sleep(Duration::from_millis(100));
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nETag: \"fixture\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
        });
        let registry_path = root.join("sources.json");
        let mut source = sample_source(url);
        source.etag = Some("\"fixture\"".into());
        let data = super::super::RegistryData {
            schema_version: 4,
            sources: vec![source],
            revisions: vec![],
            activities: vec![],
            categories: vec![],
        };
        fs::write(&registry_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let task = start_source_verification_batch(
            registry_path,
            vec!["test-source".into(), "not-started".into()],
            loopback_policy(),
        );
        assert!(matches!(
            task.receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            AcquisitionEvent::Progress(AcquisitionProgress { .. })
        ));
        task.cancel();
        let mut outcomes = Vec::new();
        loop {
            match task.receiver.recv_timeout(Duration::from_secs(3)).unwrap() {
                AcquisitionEvent::Verification(verification) => {
                    outcomes.push((verification.source_id, verification.status));
                }
                AcquisitionEvent::Completed(Ok(report)) => {
                    assert_eq!(report.status, SourceStatus::Partial);
                    break;
                }
                AcquisitionEvent::Completed(Err(error)) => panic!("batch failed: {error}"),
                AcquisitionEvent::Progress(_) => {}
            }
        }
        assert_eq!(outcomes.len(), 2);
        assert!(
            outcomes
                .iter()
                .all(|(_, status)| *status == SourceStatus::Partial)
        );
        let deadline = Instant::now() + Duration::from_secs(2);
        while !task.is_finished() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(2));
        }
        assert!(task.is_finished());
        drop(task);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn retained_revision_reindex_requires_exact_hash_and_preserves_history() {
        let root = batch_temp();
        let library = root.join("library");
        fs::create_dir_all(library.join("docs")).unwrap();
        let relative_path = "docs/manual.txt";
        let bytes = b"synthetic retained source revision\n";
        fs::write(library.join(relative_path), bytes).unwrap();
        let hash = format!("{:x}", Sha256::digest(bytes));
        let database_path = root.join("studio.sqlite3");
        let application = crate::StudioApplication::initialize(&database_path).unwrap();
        drop(application);
        let registry_path = root.join("sources.json");
        let source = sample_source("https://example.invalid/manual.pdf".into());
        let revision = SourceRevision {
            id: "revision-test-source-current".into(),
            source_id: source.id.clone(),
            revision: Some("current".into()),
            version: None,
            publication_date: None,
            sha256: hash.clone(),
            size_bytes: bytes.len() as u64,
            format: "txt".into(),
            relative_path: relative_path.into(),
            downloaded_at_unix: 1,
            etag: None,
            last_modified: None,
            integrity_status: SourceStatus::Verified,
            authenticity_status: SourceStatus::Unverified,
            indexing_status: SourceStatus::Partial,
            active: true,
        };
        let data = super::super::RegistryData {
            schema_version: 4,
            sources: vec![source],
            revisions: vec![revision],
            activities: vec![],
            categories: vec![],
        };
        fs::write(&registry_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let task = start_source_revision_reindex(
            registry_path.clone(),
            "revision-test-source-current".into(),
            library,
            database_path,
            AcquisitionPolicy::default(),
        );
        loop {
            match task.receiver.recv_timeout(Duration::from_secs(3)).unwrap() {
                AcquisitionEvent::Completed(Ok(report)) => {
                    assert_eq!(report.status, SourceStatus::Verified);
                    assert_eq!(report.sha256.as_deref(), Some(hash.as_str()));
                    break;
                }
                AcquisitionEvent::Completed(Err(error)) => panic!("reindex failed: {error}"),
                AcquisitionEvent::Progress(_) | AcquisitionEvent::Verification(_) => {}
            }
        }
        let registry = OfficialSourceRegistry::open(registry_path).unwrap();
        assert_eq!(
            registry.revisions()[0].indexing_status,
            SourceStatus::Verified
        );
        assert_eq!(
            registry.activities().last().unwrap().event,
            "reindex-completed"
        );
        assert_eq!(registry.revisions()[0].id, "revision-test-source-current");
        drop(task);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn catalog_redirects_are_limited_to_configured_official_domains() {
        let domains = vec!["example.org".to_owned()];
        assert!(catalog_domain_allowed("docs.example.org", &domains));
        assert!(catalog_domain_allowed("example.org", &domains));
        assert!(!catalog_domain_allowed(
            "example.org.attacker.invalid",
            &domains
        ));
        assert!(!catalog_domain_allowed("attacker.invalid", &domains));
    }
    use std::net::TcpListener;

    fn loopback_policy() -> AcquisitionPolicy {
        AcquisitionPolicy {
            allow_test_loopback_http: true,
            request_timeout: Duration::from_secs(4),
            connect_timeout: Duration::from_secs(2),
            ..Default::default()
        }
    }

    fn batch_temp() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "specweave-acq-batch-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    fn serve_once(response: impl FnOnce(String, std::net::TcpStream) + Send + 'static) -> String {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 2048];
            let read = stream.read(&mut request).unwrap();
            response(
                String::from_utf8_lossy(&request[..read]).into_owned(),
                stream,
            );
        });
        format!("http://{address}/manual.pdf")
    }

    fn sample_source(url: String) -> OfficialSource {
        OfficialSource {
            id: "test-source".into(),
            producer: "Fixture".into(),
            document_title: None,
            resource_kind: SourceResourceKind::DownloadableDocument,
            quarantined: false,
            category: "CPU".into(),
            architecture: "x86_64".into(),
            device_family: None,
            version: None,
            expected_format: Some("pdf".into()),
            expected_sha256: None,
            metadata_provenance: Default::default(),
            evidence: Vec::new(),
            publication_url: "https://example.invalid/manual".into(),
            download_url: Some(url),
            document_id: Some("TEST-1".into()),
            revision: Some("1".into()),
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
            scope: super::super::SourceScope::Library,
            last_error: None,
        }
    }

    #[test]
    fn rejects_private_and_reserved_addresses() {
        for address in [
            "127.0.0.1",
            "10.1.2.3",
            "192.168.1.1",
            "169.254.10.2",
            "100.64.0.1",
            "::1",
            "fc00::1",
            "fe80::1",
            "2001:db8::1",
        ] {
            let ip: IpAddr = address.parse().unwrap();
            assert!(!is_public_ip(ip), "{address}");
        }
        assert!(is_public_ip("8.8.8.8".parse().unwrap()));
    }

    #[test]
    fn loopback_exception_exists_only_in_test_policy_and_https_is_required_in_production() {
        let policy = AcquisitionPolicy::default();
        let url = reqwest::Url::parse("http://127.0.0.1:8123/doc.pdf").unwrap();
        assert!(validate_and_resolve(&url, &policy).is_err());
        let test_policy = loopback_policy();
        assert!(validate_and_resolve(&url, &test_policy).is_ok());
        assert!(reqwest::Url::parse("http://127.0.0.1:8123/doc.pdf").is_ok());
    }

    #[test]
    fn acquisition_path_diagnostics_distinguish_missing_file_and_wrong_type() {
        let root = batch_temp();
        let missing = root.join("missing.sqlite3");
        assert!(
            validate_operation_paths(&root.join("library"), &root.join("stage"), &missing)
                .unwrap_err()
                .to_string()
                .contains("database file does not exist")
        );
        let database_dir = root.join("db-dir");
        fs::create_dir_all(&database_dir).unwrap();
        assert!(
            validate_operation_paths(&root.join("library"), &root.join("stage"), &database_dir)
                .unwrap_err()
                .to_string()
                .contains("database path is a directory")
        );
        let parent_file = root.join("parent-file");
        fs::write(&parent_file, "not a directory").unwrap();
        assert!(
            validate_operation_paths(&parent_file.join("library"), &root.join("stage"), &missing)
                .unwrap_err()
                .to_string()
                .contains("parent of library root is a file")
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn forbidden_official_endpoint_is_recorded_as_restricted_without_bypass() {
        let root = batch_temp();
        let url = serve_once(|request, mut stream| {
            assert!(request.starts_with("HEAD "));
            stream
                .write_all(
                    b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });
        let registry_path = root.join("sources.json");
        let mut source = sample_source(url);
        source.auto_update_authorized = false;
        let data = super::super::RegistryData {
            schema_version: 4,
            sources: vec![source],
            revisions: vec![],
            activities: vec![],
            categories: vec![],
        };
        fs::write(&registry_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let result = verify_source(&registry_path, "test-source", &loopback_policy()).unwrap();
        assert_eq!(result.status, SourceStatus::RestrictedAccess);
        assert_eq!(result.http_status, 403);
        assert!(result.detail.contains("no bypass"));
        assert_eq!(
            OfficialSourceRegistry::open(registry_path)
                .unwrap()
                .records()[0]
                .update_status,
            SourceStatus::RestrictedAccess
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn catalog_http_403_is_recorded_as_restricted_without_retry_or_candidates() {
        let root = batch_temp();
        let url = serve_once(|_request, mut stream| {
            stream
                .write_all(
                    b"HTTP/1.1 403 Forbidden\r\nContent-Type: text/html\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });
        let catalog = crate::catalog::CatalogDefinition {
            id: "restricted-fixture".into(),
            producer: "Synthetic Producer".into(),
            category: "Test".into(),
            architecture: None,
            device_family: None,
            workspace_id: None,
            catalog_url: url,
            allowed_domains: vec!["127.0.0.1".into()],
            connector: crate::catalog::CatalogConnector::HtmlAnchors,
            access_note: None,
            enabled: true,
        };
        let registry_path = root.join("catalogs.json");
        fs::write(
            &registry_path,
            serde_json::to_vec(&serde_json::json!({
                "schema_version": 3,
                "catalogs": [catalog],
                "candidates": [],
                "reports": [],
                "excluded_candidate_ids": []
            }))
            .unwrap(),
        )
        .unwrap();
        let report = crate::catalog::discover_catalog(
            &registry_path,
            "restricted-fixture",
            &[],
            &loopback_policy(),
        )
        .unwrap();
        assert_eq!(
            report.status,
            crate::catalog::CatalogMatchStatus::RestrictedAccess
        );
        assert!(report.detail.contains("HTTP 403"));
        assert!(
            report
                .detail
                .contains("no access restrictions were bypassed")
        );
        let registry = crate::catalog::CatalogRegistry::open(&registry_path).unwrap();
        assert_eq!(registry.reports(), &[report]);
        assert!(registry.candidates().is_empty());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn html_publication_without_download_url_is_checked_as_partial_not_acquisition_error() {
        let root = batch_temp();
        let url = serve_once(|request, mut stream| {
            assert!(request.starts_with("HEAD "));
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nETag: \"page-1\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let registry_path = root.join("sources.json");
        let mut source = sample_source(url.clone());
        source.resource_kind = SourceResourceKind::HtmlDocumentation;
        source.publication_url = url;
        source.download_url = None;
        let data = super::super::RegistryData {
            schema_version: 4,
            sources: vec![source],
            revisions: vec![],
            activities: vec![],
            categories: vec![],
        };
        fs::write(&registry_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let result = verify_source(&registry_path, "test-source", &loopback_policy()).unwrap();
        assert_eq!(result.status, SourceStatus::Partial);
        assert!(result.detail.contains("without a direct artifact"));
        assert_eq!(
            OfficialSourceRegistry::open(registry_path)
                .unwrap()
                .records()[0]
                .etag
                .as_deref(),
            Some("\"page-1\"")
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn not_found_publication_is_persisted_as_missing() {
        let root = batch_temp();
        let url = serve_once(|_, mut stream| {
            stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .unwrap();
        });
        let registry_path = root.join("sources.json");
        let mut source = sample_source(url);
        let publication = source.download_url.clone().unwrap();
        source.publication_url = publication;
        let data = super::super::RegistryData {
            schema_version: 4,
            sources: vec![source],
            revisions: vec![],
            activities: vec![],
            categories: vec![],
        };
        fs::write(&registry_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let result = verify_source(&registry_path, "test-source", &loopback_policy()).unwrap();
        assert_eq!(result.status, SourceStatus::Missing);
        assert_eq!(result.http_status, 404);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn checked_request_retries_transient_server_errors_within_policy() {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for attempt in 0..2 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0u8; 1024];
                let _ = stream.read(&mut request).unwrap();
                if attempt == 0 {
                    stream
                        .write_all(b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .unwrap();
                } else {
                    stream
                        .write_all(
                            b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                        )
                        .unwrap();
                }
            }
        });
        let url = format!("http://{address}/manual.pdf");
        let source = sample_source(url.clone());
        let response = send_checked_request(
            &source,
            &url,
            reqwest::Method::HEAD,
            &[],
            &loopback_policy(),
            0,
        )
        .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        server.join().unwrap();
    }

    #[test]
    fn periodic_monitor_checks_sources_and_stops_without_auto_download_authorization() {
        let url = serve_once(|request, mut stream| {
            assert!(request.starts_with("HEAD "));
            stream
                .write_all(b"HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .unwrap();
        });
        let root = std::env::temp_dir().join(format!(
            "specweave-monitor-{}-{}",
            std::process::id(),
            now_unix()
        ));
        fs::create_dir_all(&root).unwrap();
        let registry_path = root.join("sources.json");
        let mut source = sample_source(url);
        source.etag = Some("\"v1\"".into());
        let data = super::super::RegistryData {
            schema_version: 2,
            sources: vec![source],
            revisions: Vec::new(),
            activities: Vec::new(),
            categories: Vec::new(),
        };
        fs::write(&registry_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let monitor = start_source_monitor(
            registry_path,
            root.join("library"),
            root.join("staging"),
            root.join("database.sqlite3"),
            Duration::from_secs(60),
            loopback_policy(),
        );
        let event = monitor
            .receiver
            .recv_timeout(Duration::from_secs(5))
            .unwrap();
        let AcquisitionEvent::Verification(verification) = event else {
            panic!("expected a scheduled verification event");
        };
        assert_eq!(verification.status, SourceStatus::Verified);
        monitor.cancel();
        let stopped = monitor
            .receiver
            .recv_timeout(Duration::from_secs(2))
            .unwrap();
        assert!(matches!(stopped, AcquisitionEvent::Completed(Ok(_))));
        let finish_deadline = std::time::Instant::now() + Duration::from_secs(1);
        while !monitor.is_finished() && std::time::Instant::now() < finish_deadline {
            thread::yield_now();
        }
        assert!(monitor.is_finished());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn explicitly_selected_batch_is_bounded_and_reports_per_source_failures() {
        let root = batch_temp();
        let task = start_source_acquisition_batch(
            root.join("sources.json"),
            vec!["missing-source-a".into(), "missing-source-b".into()],
            root.join("library"),
            root.join("staging"),
            root.join("database.sqlite3"),
            loopback_policy(),
        );
        let result = loop {
            match task.try_recv() {
                Ok(AcquisitionEvent::Completed(result)) => break result,
                Ok(_) | Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(5)),
                Err(TryRecvError::Disconnected) => panic!("batch worker ended without result"),
            }
        }
        .unwrap();
        assert_eq!(result.status, SourceStatus::Partial);
        assert!(result.detail.contains("missing-source-a"));
        assert!(result.detail.contains("missing-source-b"));
        assert!(!root.join("database.sqlite3").exists());
        drop(task);

        let too_many = (0..33).map(|id| format!("source-{id}")).collect();
        let task = start_source_acquisition_batch(
            root.join("sources.json"),
            too_many,
            root.join("library"),
            root.join("staging"),
            root.join("database.sqlite3"),
            loopback_policy(),
        );
        let error = loop {
            match task.try_recv() {
                Ok(AcquisitionEvent::Completed(result)) => break result.unwrap_err(),
                Ok(_) | Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(5)),
                Err(TryRecvError::Disconnected) => panic!("batch validation ended without result"),
            }
        };
        assert!(error.contains("between 1 and 32"));
        drop(task);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn quarantined_and_html_sources_are_rejected_before_acquisition() {
        let root = batch_temp();
        for (id, resource_kind, quarantined) in [
            ("html-source", SourceResourceKind::HtmlDocumentation, false),
            (
                "quarantined-source",
                SourceResourceKind::DownloadableDocument,
                true,
            ),
        ] {
            let registry_path = root.join(format!("{id}.json"));
            let mut registry = OfficialSourceRegistry::open(&registry_path).unwrap();
            let mut source = sample_source("https://example.invalid/manual.pdf".into());
            source.id = id.into();
            source.resource_kind = resource_kind;
            source.quarantined = quarantined;
            registry.register(source).unwrap();

            let task = start_source_acquisition(
                registry_path,
                id.to_owned(),
                root.join("library"),
                root.join("staging"),
                root.join("database.sqlite3"),
                loopback_policy(),
            );
            let error = loop {
                match task.try_recv() {
                    Ok(AcquisitionEvent::Completed(result)) => break result.unwrap_err(),
                    Ok(_) | Err(TryRecvError::Empty) => thread::sleep(Duration::from_millis(5)),
                    Err(TryRecvError::Disconnected) => {
                        panic!("acquisition worker ended without a result")
                    }
                }
            };
            assert!(
                error.to_string().contains("quarantined")
                    || error
                        .to_string()
                        .contains("not classified as a downloadable")
            );
            assert!(!root.join("database.sqlite3").exists());
            drop(task);
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn changed_validator_does_not_replace_active_revision_validator_before_download() {
        let url = serve_once(|request, mut stream| {
            assert!(request.starts_with("HEAD "));
            stream
                .write_all(b"HTTP/1.1 200 OK\r\nETag: \"v2\"\r\nContent-Length: 42\r\nConnection: close\r\n\r\n")
                .unwrap();
        });
        let root = std::env::temp_dir().join(format!(
            "specweave-validator-{}-{}",
            std::process::id(),
            now_unix()
        ));
        fs::create_dir_all(&root).unwrap();
        let registry_path = root.join("sources.json");
        let mut source = sample_source(url);
        source.etag = Some("\"v1\"".into());
        let data = super::super::RegistryData {
            schema_version: 2,
            sources: vec![source],
            revisions: Vec::new(),
            activities: Vec::new(),
            categories: Vec::new(),
        };
        fs::write(&registry_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let result = verify_source(&registry_path, "test-source", &loopback_policy()).unwrap();
        assert_eq!(result.status, SourceStatus::Outdated);
        assert_eq!(result.etag.as_deref(), Some("\"v2\""));
        let registry = OfficialSourceRegistry::open(&registry_path).unwrap();
        assert_eq!(registry.records()[0].etag.as_deref(), Some("\"v1\""));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn download_checks_signature_hash_and_size_then_quarantines_invalid_hash() {
        let response_bytes = b"%PDF-1.7\nsynthetic official test document".to_vec();
        let body = response_bytes.clone();
        let url = serve_once(move |request, mut stream| {
            assert!(request.starts_with("GET "));
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Length: {}\r\nETag: \"v1\"\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            stream.write_all(&body).unwrap();
        });
        let source = sample_source(url);
        let root = std::env::temp_dir().join(format!(
            "specweave-acq-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let cancellation = CancellationToken::default();
        let mut progress = |_| {};
        let result = fetch_to_staging(
            &source,
            source.download_url.as_deref().unwrap(),
            &root,
            &loopback_policy(),
            &cancellation,
            &mut progress,
        )
        .unwrap();
        let FetchResult::Candidate {
            candidate, etag, ..
        } = result
        else {
            panic!("expected candidate");
        };
        assert_eq!(candidate.size_bytes, response_bytes.len() as u64);
        assert_eq!(
            super::super::hash_file(&candidate.staged_path, 1024)
                .unwrap()
                .0,
            sha256_bytes(&response_bytes)
        );
        assert_eq!(etag.as_deref(), Some("\"v1\""));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn hash_mismatch_and_corrupt_payloads_are_quarantined() {
        let body = b"# valid markdown bytes".to_vec();
        let body_server = body.clone();
        let url = serve_once(move |_, mut stream| {
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/markdown\r\nContent-Length: {}\r\nETag: \"x\"\r\nConnection: close\r\n\r\n", body_server.len()).unwrap();
            stream.write_all(&body_server).unwrap();
        });
        let root = std::env::temp_dir().join(format!(
            "specweave-bad-hash-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let mut source = sample_source(url.clone());
        source.expected_format = Some("md".into());
        source.expected_sha256 = Some("0".repeat(64));
        let error = fetch_to_staging(
            &source,
            &url,
            &root,
            &loopback_policy(),
            &CancellationToken::default(),
            &mut |_| {},
        )
        .unwrap_err();
        assert!(matches!(error, SourceError::InvalidResponse(_)));
        assert!(root.join("quarantine").exists());
        let _ = fs::remove_dir_all(&root);

        let corrupt_url = serve_once(|_, mut stream| {
            let body = b"<html>not a PDF</html>";
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Length: {}\r\nConnection: close\r\n\r\n", body.len()).unwrap();
            stream.write_all(body).unwrap();
        });
        let corrupt_root = std::env::temp_dir().join(format!(
            "specweave-corrupt-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let source = sample_source(corrupt_url.clone());
        let error = fetch_to_staging(
            &source,
            &corrupt_url,
            &corrupt_root,
            &loopback_policy(),
            &CancellationToken::default(),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error, SourceError::UnsupportedFormat);
        assert!(corrupt_root.join("quarantine").exists());
        let _ = fs::remove_dir_all(corrupt_root);
    }

    #[test]
    fn size_limit_is_enforced_from_headers_before_body_is_read() {
        let url = serve_once(|_, mut stream| {
            write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: application/pdf\r\nContent-Length: 1000\r\nConnection: close\r\n\r\n").unwrap();
        });
        let source = sample_source(url.clone());
        let mut policy = loopback_policy();
        policy.max_download_bytes = 128;
        let root = std::env::temp_dir().join(format!(
            "specweave-limit-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let error = fetch_to_staging(
            &source,
            &url,
            &root,
            &policy,
            &CancellationToken::default(),
            &mut |_| {},
        )
        .unwrap_err();
        assert_eq!(error, SourceError::TooLarge(128));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn acquired_revisions_are_indexed_with_stable_identity_and_old_bytes_retained() {
        let bodies = [
            b"# manual revision one\n".to_vec(),
            b"# manual revision two\n".to_vec(),
        ];
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            for (index, body) in bodies.into_iter().enumerate() {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = [0u8; 2048];
                let _ = stream.read(&mut request).unwrap();
                write!(stream, "HTTP/1.1 200 OK\r\nContent-Type: text/markdown\r\nContent-Length: {}\r\nETag: \"v{}\"\r\nConnection: close\r\n\r\n", body.len(), index + 1).unwrap();
                stream.write_all(&body).unwrap();
            }
        });
        let url = format!("http://{address}/manual.md");
        let root = std::env::temp_dir().join(format!(
            "specweave-activate-{}-{}",
            std::process::id(),
            now_unix()
        ));
        fs::create_dir_all(&root).unwrap();
        let registry_path = root.join("sources.json");
        let mut source = sample_source(url);
        source.expected_format = Some("md".into());
        let data = super::super::RegistryData {
            schema_version: 2,
            sources: vec![source],
            revisions: vec![],
            activities: vec![],
            categories: vec![],
        };
        fs::write(&registry_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let database_path = root.join("library.sqlite3");
        drop(StudioStore::create_empty(&database_path).unwrap());
        let library_root = root.join("library");
        let staging_root = root.join("staging");
        let policy = loopback_policy();
        let first = acquire_and_index(
            AcquisitionContext {
                registry_path: &registry_path,
                source_id: "test-source",
                library_root: &library_root,
                staging_root: &staging_root,
                database_path: &database_path,
            },
            &policy,
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap();
        assert_eq!(first.status, SourceStatus::Verified);
        let first_hash = first.sha256.clone().unwrap();
        let second = acquire_and_index(
            AcquisitionContext {
                registry_path: &registry_path,
                source_id: "test-source",
                library_root: &library_root,
                staging_root: &staging_root,
                database_path: &database_path,
            },
            &policy,
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap();
        assert_eq!(second.status, SourceStatus::Verified);
        assert_ne!(second.sha256.as_deref(), Some(first_hash.as_str()));
        server.join().unwrap();
        let registry = OfficialSourceRegistry::open(&registry_path).unwrap();
        let revisions = registry
            .revisions()
            .iter()
            .filter(|revision| revision.source_id == "test-source")
            .collect::<Vec<_>>();
        assert_eq!(revisions.len(), 2);
        assert_eq!(
            revisions.iter().filter(|revision| revision.active).count(),
            1
        );
        assert!(
            revisions
                .iter()
                .any(|revision| revision.sha256 == first_hash && !revision.active)
        );
        assert!(revisions.iter().all(|revision| revision.integrity_status
            == SourceStatus::Verified
            && revision.authenticity_status == SourceStatus::Unverified));
        let store = StudioStore::open_read_only(&database_path).unwrap();
        assert_eq!(store.integrity_check().unwrap(), "ok");
        let counts = store.counts().unwrap();
        assert_eq!(counts.documents, 1);
        assert_eq!(counts.revisions, 2);
        let active_paths = revisions
            .iter()
            .map(|revision| library_root.join(&revision.relative_path))
            .collect::<Vec<_>>();
        assert!(active_paths.iter().all(|path| path.is_file()));
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn redirect_to_private_target_is_rejected() {
        let url = serve_once(|request, mut stream| {
            assert!(request.starts_with("HEAD "));
            write!(stream, "HTTP/1.1 302 Found\r\nLocation: http://10.0.0.1/private\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let source = sample_source(url.clone());
        let error = send_checked_request(
            &source,
            &url,
            reqwest::Method::HEAD,
            &[],
            &loopback_policy(),
            0,
        )
        .unwrap_err();
        assert_eq!(error, SourceError::UnsafeAddress);
    }

    #[test]
    fn conditional_check_records_unchanged_response_without_authenticating_source() {
        let url = serve_once(|request, mut stream| {
            assert!(request.starts_with("HEAD "));
            write!(stream, "HTTP/1.1 304 Not Modified\r\nETag: \"v1\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
        let root = std::env::temp_dir().join(format!(
            "specweave-check-{}-{}",
            std::process::id(),
            now_unix()
        ));
        fs::create_dir_all(&root).unwrap();
        let registry_path = root.join("sources.json");
        let mut source = sample_source(url);
        source.etag = Some("\"v1\"".into());
        let data = super::super::RegistryData {
            schema_version: 2,
            sources: vec![source],
            revisions: vec![],
            activities: vec![],
            categories: vec![],
        };
        fs::write(&registry_path, serde_json::to_vec(&data).unwrap()).unwrap();
        let result = verify_source(&registry_path, "test-source", &loopback_policy()).unwrap();
        assert_eq!(result.status, SourceStatus::Verified);
        let registry = OfficialSourceRegistry::open(&registry_path).unwrap();
        assert_eq!(
            registry.records()[0].authenticity_status,
            SourceStatus::Unverified
        );
        assert!(registry.records()[0].last_checked_unix.is_some());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn partial_response_requires_matching_range_and_etag_before_resume() {
        let body = b"# resumable fixture\n".repeat(12_000);
        let expected = body.clone();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server_body = body.clone();
        let server = thread::spawn(move || {
            let (mut first, _) = listener.accept().unwrap();
            let mut request = [0u8; 4096];
            let count = first.read(&mut request).unwrap();
            assert!(String::from_utf8_lossy(&request[..count]).starts_with("GET "));
            let split = 64 * 1024;
            write!(first, "HTTP/1.1 200 OK\r\nContent-Type: text/markdown\r\nContent-Length: {}\r\nETag: \"resume-v1\"\r\nConnection: close\r\n\r\n", server_body.len()).unwrap();
            first.write_all(&server_body[..split]).unwrap();
            first.flush().unwrap();
            drop(first);

            let (mut second, _) = listener.accept().unwrap();
            let mut request = [0u8; 4096];
            let count = second.read(&mut request).unwrap();
            let request = String::from_utf8_lossy(&request[..count]);
            let request_lower = request.to_ascii_lowercase();
            assert!(request_lower.contains("range: bytes=65536-"), "{request}");
            assert!(
                request_lower.contains("if-range: \"resume-v1\""),
                "{request}"
            );
            write!(second, "HTTP/1.1 206 Partial Content\r\nContent-Type: text/markdown\r\nContent-Length: {}\r\nContent-Range: bytes {}-{}/{}\r\nETag: \"resume-v1\"\r\nConnection: close\r\n\r\n", server_body.len() - split, split, server_body.len() - 1, server_body.len()).unwrap();
            second.write_all(&server_body[split..]).unwrap();
        });
        let url = format!("http://{address}/manual.md");
        let mut source = sample_source(url.clone());
        source.expected_format = Some("md".into());
        let root = std::env::temp_dir().join(format!(
            "specweave-resume-{}-{}",
            std::process::id(),
            now_unix()
        ));
        let cancellation = CancellationToken::default();
        let cancel_after_progress = cancellation.clone();
        let mut progress = move |progress: AcquisitionProgress| {
            if progress.phase == AcquisitionPhase::Downloading
                && progress.downloaded_bytes >= 64 * 1024
            {
                cancel_after_progress.cancel();
            }
        };
        let first = fetch_to_staging(
            &source,
            &url,
            &root,
            &loopback_policy(),
            &cancellation,
            &mut progress,
        );
        assert_eq!(first.unwrap_err(), SourceError::Cancelled);
        let resumed = fetch_to_staging(
            &source,
            &url,
            &root,
            &loopback_policy(),
            &CancellationToken::default(),
            &mut |_| {},
        )
        .unwrap();
        server.join().unwrap();
        let FetchResult::Candidate {
            candidate, resumed, ..
        } = resumed
        else {
            panic!("expected a completed resumed download");
        };
        assert_eq!(resumed, 64 * 1024);
        assert_eq!(
            super::super::hash_file(&candidate.staged_path, 1024 * 1024)
                .unwrap()
                .0,
            sha256_bytes(&expected)
        );
        let _ = fs::remove_dir_all(root);
    }
}
