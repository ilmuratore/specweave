use studio_core::{DocumentMetadata, InventorySummary};
use studio_database::studio::ArchiveSummary;

use crate::{
    ApplicationOperationError, OperationEvent, OperationHandle, OperationStatus, StudioApplication,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LibrarySnapshotRequest {
    pub limit: u64,
    pub offset: u64,
}

impl LibrarySnapshotRequest {
    pub fn new(limit: u64, offset: u64) -> Self {
        Self {
            limit: limit.clamp(1, 2000),
            offset,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibrarySnapshotResponse {
    pub summary: Option<InventorySummary>,
    pub documents: Vec<DocumentMetadata>,
    pub documents_error: Option<String>,
    pub archives: Vec<ArchiveSummary>,
    pub archives_error: Option<String>,
}

pub type LibraryOperationStatus = OperationStatus;
pub type LibraryOperationEvent = OperationEvent<LibrarySnapshotResponse>;
pub type LibraryOperation = OperationHandle<LibrarySnapshotResponse>;

impl StudioApplication {
    /// Starts a bounded library, archive, and summary snapshot on an owned worker connection.
    pub fn start_library_snapshot(
        &self,
        request: LibrarySnapshotRequest,
    ) -> Result<LibraryOperation, ApplicationOperationError> {
        let database_path = self
            .database_path()
            .map_err(|error| ApplicationOperationError::DatabaseUnavailable(error.to_string()))?
            .to_path_buf();
        Ok(OperationHandle::spawn(
            "specweave-library",
            move |cancellation| {
                let application = StudioApplication::connect(database_path).map_err(|error| {
                    ApplicationOperationError::DatabaseUnavailable(error.to_string())
                })?;
                if cancellation.is_cancelled() {
                    return Err(ApplicationOperationError::Cancelled);
                }
                let summary = application.statistics().ok();
                if cancellation.is_cancelled() {
                    return Err(ApplicationOperationError::Cancelled);
                }
                let (documents, documents_error) =
                    match application.documents(request.limit, request.offset) {
                        Ok(documents) => (documents, None),
                        Err(error) => (Vec::new(), Some(error.to_string())),
                    };
                if cancellation.is_cancelled() {
                    return Err(ApplicationOperationError::Cancelled);
                }
                let (archives, archives_error) = match application.archives() {
                    Ok(archives) => (archives, None),
                    Err(error) => (Vec::new(), Some(error.to_string())),
                };
                Ok(LibrarySnapshotResponse {
                    summary,
                    documents,
                    documents_error,
                    archives,
                    archives_error,
                })
            },
        ))
    }
}
