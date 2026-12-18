use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread::{self, JoinHandle},
};

use studio_core::{CancellationToken, SearchHit};

use crate::StudioApplication;

static NEXT_SEARCH_OPERATION_ID: AtomicU64 = AtomicU64::new(1);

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplicationOperationError {
    DatabaseUnavailable(String),
    SearchFailed(String),
    Cancelled,
    WorkerStartFailed(String),
    WorkerPanicked(String),
    WorkerStopped,
}

impl std::fmt::Display for ApplicationOperationError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::DatabaseUnavailable(message)
            | Self::SearchFailed(message)
            | Self::WorkerStartFailed(message)
            | Self::WorkerPanicked(message) => formatter.write_str(message),
            Self::Cancelled => formatter.write_str("Search cancelled"),
            Self::WorkerStopped => formatter.write_str("Search worker stopped without a result"),
        }
    }
}

impl std::error::Error for ApplicationOperationError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchOperationStatus {
    Queued,
    Running,
    Cancelling,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SearchOperationEvent {
    Started {
        operation_id: u64,
        query: String,
    },
    Finished {
        operation_id: u64,
        result: Result<SearchResponse, ApplicationOperationError>,
    },
}

pub struct SearchOperation {
    id: u64,
    cancellation: CancellationToken,
    receiver: Receiver<SearchOperationEvent>,
    status: Arc<Mutex<SearchOperationStatus>>,
    worker: Option<JoinHandle<()>>,
}

impl SearchOperation {
    fn spawn(
        request: SearchRequest,
        execute: impl FnOnce(
            &SearchRequest,
            &CancellationToken,
        ) -> Result<SearchResponse, ApplicationOperationError>
        + Send
        + 'static,
    ) -> Self {
        let id = NEXT_SEARCH_OPERATION_ID.fetch_add(1, Ordering::Relaxed);
        let cancellation = CancellationToken::default();
        let worker_cancellation = cancellation.clone();
        let status = Arc::new(Mutex::new(SearchOperationStatus::Queued));
        let worker_status = Arc::clone(&status);
        let (sender, receiver) = mpsc::channel();
        let worker_sender = sender.clone();
        let worker = thread::Builder::new()
            .name(format!("specweave-search-{id}"))
            .spawn(move || {
                set_status(&worker_status, SearchOperationStatus::Running);
                let _ = worker_sender.send(SearchOperationEvent::Started {
                    operation_id: id,
                    query: request.query.clone(),
                });
                let result = catch_unwind(AssertUnwindSafe(|| {
                    if worker_cancellation.is_cancelled() {
                        return Err(ApplicationOperationError::Cancelled);
                    }
                    execute(&request, &worker_cancellation)
                }))
                .unwrap_or_else(|payload| {
                    Err(ApplicationOperationError::WorkerPanicked(panic_message(
                        payload,
                    )))
                });
                let terminal_status = match &result {
                    Ok(_) => SearchOperationStatus::Completed,
                    Err(ApplicationOperationError::Cancelled) => SearchOperationStatus::Cancelled,
                    Err(_) => SearchOperationStatus::Failed,
                };
                set_status(&worker_status, terminal_status);
                let _ = worker_sender.send(SearchOperationEvent::Finished {
                    operation_id: id,
                    result,
                });
            });
        let worker = match worker {
            Ok(worker) => Some(worker),
            Err(error) => {
                set_status(&status, SearchOperationStatus::Failed);
                let _ = sender.send(SearchOperationEvent::Finished {
                    operation_id: id,
                    result: Err(ApplicationOperationError::WorkerStartFailed(
                        error.to_string(),
                    )),
                });
                None
            }
        };
        Self {
            id,
            cancellation,
            receiver,
            status,
            worker,
        }
    }

    pub fn id(&self) -> u64 {
        self.id
    }

    pub fn status(&self) -> SearchOperationStatus {
        *self
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn cancel(&mut self) {
        if matches!(
            self.status(),
            SearchOperationStatus::Queued | SearchOperationStatus::Running
        ) {
            self.cancellation.cancel();
            set_status(&self.status, SearchOperationStatus::Cancelling);
        }
    }

    pub fn try_recv(&mut self) -> Result<Option<SearchOperationEvent>, ApplicationOperationError> {
        match self.receiver.try_recv() {
            Ok(event) => {
                if matches!(event, SearchOperationEvent::Finished { .. }) {
                    self.join_worker()?;
                }
                Ok(Some(event))
            }
            Err(TryRecvError::Empty) => Ok(None),
            Err(TryRecvError::Disconnected) => {
                self.join_worker()?;
                Err(ApplicationOperationError::WorkerStopped)
            }
        }
    }

    fn join_worker(&mut self) -> Result<(), ApplicationOperationError> {
        if let Some(worker) = self.worker.take() {
            worker.join().map_err(|payload| {
                ApplicationOperationError::WorkerPanicked(panic_message(payload))
            })?;
        }
        Ok(())
    }
}

impl Drop for SearchOperation {
    fn drop(&mut self) {
        self.cancellation.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn set_status(status: &Mutex<SearchOperationStatus>, value: SearchOperationStatus) {
    *status
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner) = value;
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    payload
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| {
            payload
                .downcast_ref::<&str>()
                .map(|message| (*message).to_owned())
        })
        .unwrap_or_else(|| "Search worker panicked".into())
}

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
        Ok(SearchOperation::spawn(
            request,
            move |request, cancellation| {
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
                    query: request.query.clone(),
                    hits,
                })
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn receive_finished(operation: &mut SearchOperation) -> SearchOperationEvent {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            if let Some(event) = operation.try_recv().expect("worker event is valid")
                && matches!(event, SearchOperationEvent::Finished { .. })
            {
                return event;
            }
            assert!(Instant::now() < deadline, "search operation did not finish");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn search_contract_clamps_result_count_and_reports_completion() {
        let request = SearchRequest::new("  x2APIC  ", 50_000);
        assert_eq!(request.limit, 1000);
        let mut operation = SearchOperation::spawn(request, |request, _| {
            Ok(SearchResponse {
                query: request.query.clone(),
                hits: Vec::new(),
            })
        });
        let event = receive_finished(&mut operation);
        assert!(matches!(
            event,
            SearchOperationEvent::Finished { result: Ok(_), .. }
        ));
        assert_eq!(operation.status(), SearchOperationStatus::Completed);
    }

    #[test]
    fn cancellation_reaches_the_worker_and_terminates_the_operation() {
        let mut operation = SearchOperation::spawn(SearchRequest::new("slow", 10), |_, token| {
            while !token.is_cancelled() {
                thread::sleep(Duration::from_millis(1));
            }
            Err(ApplicationOperationError::Cancelled)
        });
        operation.cancel();
        assert!(matches!(
            receive_finished(&mut operation),
            SearchOperationEvent::Finished {
                result: Err(ApplicationOperationError::Cancelled),
                ..
            }
        ));
        assert_eq!(operation.status(), SearchOperationStatus::Cancelled);
    }

    #[test]
    fn worker_errors_are_preserved_by_the_operation_contract() {
        let mut operation = SearchOperation::spawn(SearchRequest::new("fixture", 5), |_, _| {
            Err(ApplicationOperationError::SearchFailed(
                "synthetic FTS failure".into(),
            ))
        });
        assert!(matches!(
            receive_finished(&mut operation),
            SearchOperationEvent::Finished {
                result: Err(ApplicationOperationError::SearchFailed(message)),
                ..
            } if message == "synthetic FTS failure"
        ));
        assert_eq!(operation.status(), SearchOperationStatus::Failed);
    }
}
