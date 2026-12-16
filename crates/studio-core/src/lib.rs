use serde::{Deserialize, Serialize};
use std::{
    fmt, io,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub type Result<T> = std::result::Result<T, StudioError>;

#[derive(Debug)]
pub struct StudioError(pub String);

impl fmt::Display for StudioError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StudioError {}

impl From<io::Error> for StudioError {
    fn from(value: io::Error) -> Self {
        Self(value.to_string())
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceCount {
    pub source_type: String,
    pub count: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct InventorySummary {
    pub schema_version: Option<String>,
    pub sqlite_version: String,
    pub database_read_only: bool,
    pub source_types: Vec<SourceCount>,
    pub records: u64,
    pub technical_sources: u64,
    pub bytes: u64,
    pub pages: u64,
    pub chunks: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SearchHit {
    pub library_id: String,
    pub source_type: String,
    pub stable_label: String,
    pub stored_label: String,
    pub document_id: String,
    pub title: String,
    pub producer: String,
    pub revision: Option<String>,
    pub path: String,
    pub locator: String,
    pub snippet: String,
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PageReference {
    pub physical_page: Option<u64>,
    pub printed_page: Option<String>,
    pub section: Option<String>,
    pub locator: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocumentMetadata {
    pub id: String,
    pub path: String,
    pub name: String,
    pub format: Option<String>,
    pub size_bytes: Option<u64>,
    pub sha256: Option<String>,
    pub source_type: Option<String>,
    pub title: String,
    pub producer: String,
    pub publication_id: Option<String>,
    pub revision: Option<String>,
    pub published: Option<String>,
    pub architecture: Option<String>,
    pub family: Option<String>,
    pub doc_type: Option<String>,
    pub license: Option<String>,
    pub restrictions: Option<String>,
    pub status: Option<String>,
    pub metadata_json: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocumentView {
    pub metadata: DocumentMetadata,
    pub stored_label: String,
    pub locator: String,
    pub excerpt: String,
    pub pages: Vec<PageReference>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkspaceStatus {
    pub root: String,
    pub branch: String,
    pub head_sha: String,
    pub origin: Option<String>,
    pub upstream: Option<String>,
    pub ahead: Option<u64>,
    pub behind: Option<u64>,
    pub modified: Vec<String>,
    pub staged: Vec<String>,
    pub untracked: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct DocumentReference {
    pub document_id: String,
    pub revision_id: String,
    pub sha256: String,
    pub page_physical: Option<u64>,
    pub page_printed: Option<String>,
    pub section_id: Option<String>,
    pub chunk_label: Option<String>,
    pub provenance: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct CodeReference {
    pub workspace_id: String,
    pub repository_id: Option<String>,
    pub commit_sha: Option<String>,
    pub relative_path: String,
    pub line_start: u64,
    pub line_end: u64,
    pub symbol_id: Option<String>,
    pub source_sha256: String,
    pub state: SourceState,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub enum SourceState {
    Committed,
    Staged,
    WorkingTree,
}

#[derive(Debug, Clone, Default)]
pub struct CancellationToken(Arc<AtomicBool>);

impl CancellationToken {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }

    pub fn is_cancelled(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

pub fn stable_label(document_id: &str, locator: &str, stored_label: &str) -> String {
    let parts: Vec<_> = stored_label.splitn(4, ':').collect();
    if parts.len() == 4 && parts[1] == document_id {
        return stored_label.to_owned();
    }
    let offset = stored_label.rsplit(':').next().unwrap_or("0");
    format!("sw:{document_id}:{}:{offset}", locator.replace(' ', "_"))
}

#[cfg(test)]
mod tests {
    use super::stable_label;

    #[test]
    fn stable_label_preserves_existing_namespaces_and_generates_generic_labels() {
        assert_eq!(
            stable_label("abc", "PDF p. 18", "legacy:abc:PDF_p._18:0"),
            "legacy:abc:PDF_p._18:0"
        );
        assert_eq!(
            stable_label("abc", "PDF p. 18", "chunk:7"),
            "sw:abc:PDF_p._18:7"
        );
    }
}
