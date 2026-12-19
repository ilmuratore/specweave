use std::path::PathBuf;

use studio_core::{DocumentView, SearchHit};

use crate::{
    ApplicationOperationError, OperationEvent, OperationHandle, OperationStatus, StudioApplication,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReaderRequest {
    ResolveLabel {
        label: String,
        library_root: PathBuf,
    },
    FirstDocumentReference {
        document_id: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReaderResponse {
    ResolvedLabel {
        label: String,
        library_root: PathBuf,
        document: Option<Box<DocumentView>>,
        source_path: Option<PathBuf>,
    },
    FirstDocumentReference {
        document_id: String,
        hit: Option<Box<SearchHit>>,
    },
}

pub type ReaderOperationStatus = OperationStatus;
pub type ReaderOperationEvent = OperationEvent<ReaderResponse>;
pub type ReaderOperation = OperationHandle<ReaderResponse>;

impl StudioApplication {
    /// Starts label/reference resolution for the Reader on an owned worker connection.
    pub fn start_reader_operation(
        &self,
        request: ReaderRequest,
    ) -> Result<ReaderOperation, ApplicationOperationError> {
        let database_path = self
            .database_path()
            .map_err(|error| ApplicationOperationError::DatabaseUnavailable(error.to_string()))?
            .to_path_buf();
        Ok(OperationHandle::spawn(
            "specweave-reader",
            move |cancellation| {
                let application = StudioApplication::connect(database_path).map_err(|error| {
                    ApplicationOperationError::DatabaseUnavailable(error.to_string())
                })?;
                if cancellation.is_cancelled() {
                    return Err(ApplicationOperationError::Cancelled);
                }
                match request {
                    ReaderRequest::ResolveLabel {
                        label,
                        library_root,
                    } => {
                        let document = application.resolve_label(&label).map_err(|error| {
                            ApplicationOperationError::SearchFailed(error.to_string())
                        })?;
                        if cancellation.is_cancelled() {
                            return Err(ApplicationOperationError::Cancelled);
                        }
                        let source_path = document.as_ref().and_then(|document| {
                            application
                                .resolve_source_path(&document.metadata.id, &library_root)
                                .ok()
                                .flatten()
                        });
                        Ok(ReaderResponse::ResolvedLabel {
                            label,
                            library_root,
                            document: document.map(Box::new),
                            source_path,
                        })
                    }
                    ReaderRequest::FirstDocumentReference { document_id } => {
                        let hit = application.first_document_reference(&document_id).map_err(
                            |error| ApplicationOperationError::SearchFailed(error.to_string()),
                        )?;
                        Ok(ReaderResponse::FirstDocumentReference {
                            document_id,
                            hit: hit.map(Box::new),
                        })
                    }
                }
            },
        ))
    }
}
