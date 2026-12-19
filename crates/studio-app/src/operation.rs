use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread::{self, JoinHandle},
};

use studio_core::CancellationToken;

static NEXT_OPERATION_ID: AtomicU64 = AtomicU64::new(1);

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
            Self::Cancelled => formatter.write_str("Operation cancelled"),
            Self::WorkerStopped => formatter.write_str("Worker stopped without a result"),
        }
    }
}

impl std::error::Error for ApplicationOperationError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationStatus {
    Queued,
    Running,
    Cancelling,
    Completed,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationEvent<T> {
    Started {
        operation_id: u64,
    },
    Finished {
        operation_id: u64,
        result: Result<Box<T>, ApplicationOperationError>,
    },
}

/// Owned, cancellable background worker handle shared by `studio-app` operations.
pub struct OperationHandle<T: Send + 'static> {
    id: u64,
    cancellation: CancellationToken,
    receiver: Receiver<OperationEvent<T>>,
    status: Arc<Mutex<OperationStatus>>,
    worker: Option<JoinHandle<()>>,
}

impl<T: Send + 'static> OperationHandle<T> {
    pub fn spawn(
        thread_prefix: &'static str,
        execute: impl FnOnce(&CancellationToken) -> Result<T, ApplicationOperationError>
        + Send
        + 'static,
    ) -> Self {
        let id = NEXT_OPERATION_ID.fetch_add(1, Ordering::Relaxed);
        let cancellation = CancellationToken::default();
        let worker_cancellation = cancellation.clone();
        let status = Arc::new(Mutex::new(OperationStatus::Queued));
        let worker_status = Arc::clone(&status);
        let (sender, receiver) = mpsc::channel();
        let worker_sender = sender.clone();
        let worker = thread::Builder::new()
            .name(format!("{thread_prefix}-{id}"))
            .spawn(move || {
                set_status(&worker_status, OperationStatus::Running);
                let _ = worker_sender.send(OperationEvent::Started { operation_id: id });
                let result = catch_unwind(AssertUnwindSafe(|| {
                    if worker_cancellation.is_cancelled() {
                        return Err(ApplicationOperationError::Cancelled);
                    }
                    execute(&worker_cancellation)
                }))
                .unwrap_or_else(|payload| {
                    Err(ApplicationOperationError::WorkerPanicked(panic_message(
                        payload,
                    )))
                });
                let terminal_status = match &result {
                    Ok(_) => OperationStatus::Completed,
                    Err(ApplicationOperationError::Cancelled) => OperationStatus::Cancelled,
                    Err(_) => OperationStatus::Failed,
                };
                set_status(&worker_status, terminal_status);
                let _ = worker_sender.send(OperationEvent::Finished {
                    operation_id: id,
                    result: result.map(Box::new),
                });
            });
        let worker = match worker {
            Ok(worker) => Some(worker),
            Err(error) => {
                set_status(&status, OperationStatus::Failed);
                let _ = sender.send(OperationEvent::Finished {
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

    pub fn status(&self) -> OperationStatus {
        *self
            .status
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn cancel(&mut self) {
        if matches!(
            self.status(),
            OperationStatus::Queued | OperationStatus::Running
        ) {
            self.cancellation.cancel();
            set_status(&self.status, OperationStatus::Cancelling);
        }
    }

    pub fn try_recv(&mut self) -> Result<Option<OperationEvent<T>>, ApplicationOperationError> {
        match self.receiver.try_recv() {
            Ok(event) => {
                if matches!(event, OperationEvent::Finished { .. }) {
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

impl<T: Send + 'static> Drop for OperationHandle<T> {
    fn drop(&mut self) {
        self.cancellation.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn set_status(status: &Mutex<OperationStatus>, value: OperationStatus) {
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
        .unwrap_or_else(|| "Operation worker panicked".into())
}
