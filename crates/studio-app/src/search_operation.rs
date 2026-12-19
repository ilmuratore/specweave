use studio_core::SearchHit;

use crate::{
    ApplicationOperationError, OperationEvent, OperationHandle, OperationStatus, StudioApplication,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchRequest {
    pub query: String,
    pub limit: u64,
}

impl SearchRequest {
    pub fn new(query: impl Into<String>, limit: u64) -> Self {
        Self {
            query: query.into(),
            limit: limit.clamp(1, 1000),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchResponse {
    pub query: String,
    pub hits: Vec<SearchHit>,
}

pub type SearchOperationStatus = OperationStatus;
pub type SearchOperationEvent = OperationEvent<SearchResponse>;
pub type SearchOperation = OperationHandle<SearchResponse>;

impl StudioApplication {
    /// Starts local FTS search on an owned worker and returns its cancellable operation handle.
    pub fn start_search_operation(
        &self,
        request: SearchRequest,
    ) -> Result<SearchOperation, ApplicationOperationError> {
        let database_path = self
            .database_path()
            .map_err(|error| ApplicationOperationError::DatabaseUnavailable(error.to_string()))?
            .to_path_buf();
        Ok(OperationHandle::spawn(
            "specweave-search",
            move |cancellation| {
                let mut application =
                    StudioApplication::connect(database_path).map_err(|error| {
                        ApplicationOperationError::DatabaseUnavailable(error.to_string())
                    })?;
                let hits = application
                    .search_all_cancellable(&request.query, request.limit, cancellation)
                    .map_err(|error| {
                        if cancellation.is_cancelled() {
                            ApplicationOperationError::Cancelled
                        } else {
                            ApplicationOperationError::SearchFailed(error.to_string())
                        }
                    })?;
                Ok(SearchResponse {
                    query: request.query,
                    hits,
                })
            },
        ))
    }
}
