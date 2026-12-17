use crate::{CatalogCandidate, CatalogMatchStatus, DocumentMetadata, OfficialSource, SourceStatus};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use studio_indexer::ScanReport;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AvailabilityState {
    Present,
    MissingLocal,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IndexingState {
    Indexed,
    NeedsIndexing,
    PartiallyIndexed,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpdateState {
    UpToDate,
    UpdateAvailable,
    LocalOnly,
    RevisionUnknown,
    SourceUnreachable,
    RestrictedAccess,
    VerificationRequired,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum IntegrityState {
    HashMatches,
    LocalModified,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthenticityState {
    Verified,
    Unverified,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentLifecycleRecord {
    pub title: String,
    pub path: String,
    pub sha256: Option<String>,
    pub local_revision: Option<String>,
    pub remote_revision: Option<String>,
    pub availability: AvailabilityState,
    pub indexing: IndexingState,
    pub update: UpdateState,
    pub integrity: IntegrityState,
    pub authenticity: AuthenticityState,
    pub reason: String,
    pub evidence: Vec<String>,
}

/// Reconciles independent observations. It never interprets reachability or matching names as
/// proof that a document is authentic or current.
pub fn reconcile_library_records(
    scan: &ScanReport,
    indexed: &[DocumentMetadata],
    sources: &[OfficialSource],
    candidates: &[CatalogCandidate],
) -> Vec<DocumentLifecycleRecord> {
    let indexed_by_path = indexed
        .iter()
        .map(|doc| (doc.path.as_str(), doc))
        .collect::<BTreeMap<_, _>>();
    let candidates_by_id = candidates
        .iter()
        .filter_map(|candidate| candidate.document_id.as_deref().map(|id| (id, candidate)))
        .collect::<BTreeMap<_, _>>();
    let mut records = Vec::new();
    for file in &scan.files {
        let path = file.record.relative_path.as_str();
        let indexed_doc = indexed_by_path.get(path).copied();
        let integrity = match indexed_doc.and_then(|doc| doc.sha256.as_deref()) {
            Some(hash) if hash == file.record.sha256 => IntegrityState::HashMatches,
            Some(_) => IntegrityState::LocalModified,
            None => IntegrityState::Unknown,
        };
        let source = indexed_doc.and_then(|doc| {
            sources.iter().find(|source| {
                source
                    .document_id
                    .as_deref()
                    .is_some_and(|id| doc.publication_id.as_deref() == Some(id))
                    || source.sha256.as_deref() == doc.sha256.as_deref()
            })
        });
        let candidate = indexed_doc.and_then(|doc| {
            doc.publication_id
                .as_deref()
                .and_then(|id| candidates_by_id.get(id).copied())
        });
        let update = if let Some(source) = source {
            match source.update_status {
                SourceStatus::Outdated => UpdateState::UpdateAvailable,
                SourceStatus::Unreachable => UpdateState::SourceUnreachable,
                SourceStatus::RestrictedAccess => UpdateState::RestrictedAccess,
                SourceStatus::Verified
                    if source.revision.is_some()
                        && indexed_doc.and_then(|doc| doc.revision.as_deref())
                            == source.revision.as_deref() =>
                {
                    UpdateState::UpToDate
                }
                _ => UpdateState::RevisionUnknown,
            }
        } else if let Some(candidate) = candidate {
            match candidate.status {
                CatalogMatchStatus::UpdateAvailable => UpdateState::UpdateAvailable,
                CatalogMatchStatus::UpToDate
                    if candidate.revision.is_some()
                        && indexed_doc.and_then(|doc| doc.revision.as_deref())
                            == candidate.revision.as_deref() =>
                {
                    UpdateState::UpToDate
                }
                CatalogMatchStatus::SourceUnreachable => UpdateState::SourceUnreachable,
                CatalogMatchStatus::RestrictedAccess => UpdateState::RestrictedAccess,
                _ => UpdateState::RevisionUnknown,
            }
        } else {
            UpdateState::LocalOnly
        };
        let mut evidence = vec![format!("filesystem sha256 {}", file.record.sha256)];
        if let Some(doc) = indexed_doc {
            evidence.push(format!("indexed document {}", doc.id));
        }
        if let Some(source) = source {
            evidence.push(format!(
                "official source {} status {:?}",
                source.id, source.update_status
            ));
        }
        if let Some(candidate) = candidate {
            evidence.push(format!(
                "catalog candidate {} status {:?}",
                candidate.id, candidate.status
            ));
        }
        let title = indexed_doc.map_or_else(
            || file.record.original_name.clone(),
            |doc| doc.title.clone(),
        );
        records.push(DocumentLifecycleRecord {
            title,
            path: path.to_owned(),
            sha256: Some(file.record.sha256.clone()),
            local_revision: indexed_doc.and_then(|doc| doc.revision.clone()),
            remote_revision: source.and_then(|source| source.revision.clone()).or_else(|| candidate.and_then(|candidate| candidate.revision.clone())),
            availability: AvailabilityState::Present,
            indexing: if matches!(file.record.parser, studio_indexer::ParserSupport::Unsupported { .. } | studio_indexer::ParserSupport::LimitExceeded { .. }) { IndexingState::PartiallyIndexed } else if indexed_doc.is_some() { IndexingState::Indexed } else { IndexingState::NeedsIndexing },
            update,
            integrity,
            authenticity: if source.is_some_and(|source| source.authenticity_status == SourceStatus::Verified) { AuthenticityState::Verified } else { AuthenticityState::Unverified },
            reason: "Availability, indexing, update, integrity, and authenticity are evaluated independently.".into(),
            evidence,
        });
    }
    for doc in indexed.iter().filter(|doc| {
        !scan
            .files
            .iter()
            .any(|file| file.record.relative_path == doc.path)
    }) {
        records.push(DocumentLifecycleRecord {
            title: doc.title.clone(), path: doc.path.clone(), sha256: doc.sha256.clone(), local_revision: doc.revision.clone(), remote_revision: None,
            availability: AvailabilityState::MissingLocal, indexing: IndexingState::Indexed, update: UpdateState::VerificationRequired,
            integrity: IntegrityState::Unknown, authenticity: AuthenticityState::Unverified,
            reason: "Database record exists but no matching file was found under the scanned library root.".into(), evidence: vec![format!("database document {}", doc.id)],
        });
    }
    records.sort_by(|left, right| left.path.cmp(&right.path));
    records
}

#[cfg(test)]
mod tests {
    use super::*;
    use studio_indexer::{ChangeKind, FileRecord, ParserSupport, ScanSummary, ScannedFile};

    fn scan() -> ScanReport {
        ScanReport {
            schema_version: 2,
            root: "fixture".into(),
            files: vec![ScannedFile {
                record: FileRecord {
                    relative_path: "cpu/manual.pdf".into(),
                    original_name: "manual.pdf".into(),
                    format: "pdf".into(),
                    size_bytes: 10,
                    modified_unix_ns: None,
                    sha256: "b".repeat(64),
                    document_id: "new".into(),
                    parser: ParserSupport::Supported {
                        parser: "fixture".into(),
                        version: "1".into(),
                    },
                },
                change: ChangeKind::Unchanged,
                duplicate_of: None,
            }],
            removed_paths: vec![],
            summary: ScanSummary {
                total_files: 1,
                hashed_files: 1,
                resumed_checkpoint_files: 0,
                added: 0,
                modified: 0,
                unchanged: 1,
                moved: 0,
                duplicate_files: 0,
                removed: 0,
                unsupported: 0,
                bytes_hashed: 10,
            },
        }
    }
    fn doc(path: &str, hash: &str) -> DocumentMetadata {
        DocumentMetadata {
            id: "doc1".into(),
            path: path.into(),
            name: "manual.pdf".into(),
            format: Some("pdf".into()),
            size_bytes: Some(10),
            sha256: Some(hash.into()),
            source_type: None,
            title: "Manual".into(),
            producer: "Fixture".into(),
            publication_id: Some("DOC-1".into()),
            revision: Some("1".into()),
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
    fn lifecycle_reconciliation_keeps_presence_indexing_hash_and_revision_axes_separate() {
        let report = reconcile_library_records(
            &scan(),
            &[
                doc("cpu/manual.pdf", &"a".repeat(64)),
                doc("old.pdf", &"c".repeat(64)),
            ],
            &[],
            &[],
        );
        assert_eq!(report.len(), 2);
        assert_eq!(report[0].availability, AvailabilityState::Present);
        assert_eq!(report[0].indexing, IndexingState::Indexed);
        assert_eq!(report[0].integrity, IntegrityState::LocalModified);
        assert_eq!(report[0].update, UpdateState::LocalOnly);
        assert_eq!(report[1].availability, AvailabilityState::MissingLocal);
        assert_eq!(report[1].update, UpdateState::VerificationRequired);
    }
    #[test]
    fn unindexed_physical_document_is_not_treated_as_missing() {
        let report = reconcile_library_records(&scan(), &[], &[], &[]);
        assert_eq!(report[0].availability, AvailabilityState::Present);
        assert_eq!(report[0].indexing, IndexingState::NeedsIndexing);
        assert_eq!(report[0].update, UpdateState::LocalOnly);
    }
}
