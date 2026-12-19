use std::path::{Path, PathBuf};

use studio_core::WorkspaceStatus;
use studio_workspace::{
    GitBranch, GitChange, GitCommit, GitRemote, GitRepository, inspect_git_workspace,
};

use crate::{
    ApplicationOperationError, OperationEvent, OperationHandle, OperationStatus, StudioApplication,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSnapshotRequest {
    pub root: PathBuf,
    pub history_limit: usize,
}

impl WorkspaceSnapshotRequest {
    pub fn new(root: impl Into<PathBuf>, history_limit: usize) -> Self {
        Self {
            root: root.into(),
            history_limit: history_limit.clamp(1, 200),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceSnapshotResponse {
    pub root: PathBuf,
    pub status: Option<WorkspaceStatus>,
    pub status_error: Option<String>,
    pub remotes: Vec<GitRemote>,
    pub branches: Vec<GitBranch>,
    pub changes: Vec<GitChange>,
    pub history: Vec<GitCommit>,
    pub git_error: Option<String>,
}

pub type WorkspaceOperationStatus = OperationStatus;
pub type WorkspaceOperationEvent = OperationEvent<WorkspaceSnapshotResponse>;
pub type WorkspaceOperation = OperationHandle<WorkspaceSnapshotResponse>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitActionRequest {
    AddRemote {
        root: PathBuf,
        name: String,
        url: String,
    },
    SwitchBranch {
        root: PathBuf,
        branch: String,
    },
    CreateBranch {
        root: PathBuf,
        branch: String,
    },
    Diff {
        root: PathBuf,
        path: String,
        staged: bool,
    },
    Stage {
        root: PathBuf,
        paths: Vec<PathBuf>,
    },
    Unstage {
        root: PathBuf,
        paths: Vec<PathBuf>,
    },
    Commit {
        root: PathBuf,
        message: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitActionResponse {
    Message {
        text: Option<String>,
        refresh_snapshot: bool,
    },
    Diff {
        path: String,
        content: String,
    },
}

pub type GitActionOperationEvent = OperationEvent<GitActionResponse>;
pub type GitActionOperation = OperationHandle<GitActionResponse>;

impl StudioApplication {
    /// Starts a read-only workspace and Git snapshot on an owned worker thread.
    pub fn start_workspace_snapshot(request: WorkspaceSnapshotRequest) -> WorkspaceOperation {
        OperationHandle::spawn("specweave-workspace", move |cancellation| {
            let (status, status_error) = match inspect_git_workspace(&request.root) {
                Ok(status) => (Some(status), None),
                Err(error) => (None, Some(error.to_string())),
            };
            if cancellation.is_cancelled() {
                return Err(ApplicationOperationError::Cancelled);
            }
            let (remotes, branches, changes, history, git_error) =
                match GitRepository::open(&request.root) {
                    Ok(repo) => {
                        let remotes = repo.remotes().unwrap_or_default();
                        if cancellation.is_cancelled() {
                            return Err(ApplicationOperationError::Cancelled);
                        }
                        let branches = repo.branches().unwrap_or_default();
                        if cancellation.is_cancelled() {
                            return Err(ApplicationOperationError::Cancelled);
                        }
                        let changes = repo.changes().unwrap_or_default();
                        if cancellation.is_cancelled() {
                            return Err(ApplicationOperationError::Cancelled);
                        }
                        let history = repo.history(request.history_limit).unwrap_or_default();
                        (remotes, branches, changes, history, None)
                    }
                    Err(error) => (
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        Vec::new(),
                        Some(error.to_string()),
                    ),
                };
            Ok(WorkspaceSnapshotResponse {
                root: request.root,
                status,
                status_error,
                remotes,
                branches,
                changes,
                history,
                git_error,
            })
        })
    }

    /// Runs an explicit local Git command off the UI thread.
    pub fn start_git_action(request: GitActionRequest) -> GitActionOperation {
        OperationHandle::spawn("specweave-git-action", move |cancellation| {
            if cancellation.is_cancelled() {
                return Err(ApplicationOperationError::Cancelled);
            }
            let map_err = |error: studio_core::StudioError| {
                ApplicationOperationError::SearchFailed(error.to_string())
            };
            match request {
                GitActionRequest::AddRemote { root, name, url } => {
                    let repo = GitRepository::open(root).map_err(map_err)?;
                    repo.add_remote(&name, &url).map_err(map_err)?;
                    Ok(GitActionResponse::Message {
                        text: Some("Remote added.".into()),
                        refresh_snapshot: true,
                    })
                }
                GitActionRequest::SwitchBranch { root, branch } => {
                    let repo = GitRepository::open(root).map_err(map_err)?;
                    repo.switch_branch(&branch).map_err(map_err)?;
                    Ok(GitActionResponse::Message {
                        text: None,
                        refresh_snapshot: true,
                    })
                }
                GitActionRequest::CreateBranch { root, branch } => {
                    let repo = GitRepository::open(root).map_err(map_err)?;
                    repo.create_branch(&branch).map_err(map_err)?;
                    Ok(GitActionResponse::Message {
                        text: None,
                        refresh_snapshot: true,
                    })
                }
                GitActionRequest::Diff { root, path, staged } => {
                    let repo = GitRepository::open(root).map_err(map_err)?;
                    let content = repo.diff(Path::new(&path), staged).map_err(map_err)?;
                    Ok(GitActionResponse::Diff { path, content })
                }
                GitActionRequest::Stage { root, paths } => {
                    let repo = GitRepository::open(root).map_err(map_err)?;
                    repo.stage(&paths).map_err(map_err)?;
                    Ok(GitActionResponse::Message {
                        text: None,
                        refresh_snapshot: true,
                    })
                }
                GitActionRequest::Unstage { root, paths } => {
                    let repo = GitRepository::open(root).map_err(map_err)?;
                    repo.unstage(&paths).map_err(map_err)?;
                    Ok(GitActionResponse::Message {
                        text: None,
                        refresh_snapshot: true,
                    })
                }
                GitActionRequest::Commit { root, message } => {
                    let repo = GitRepository::open(root).map_err(map_err)?;
                    let output = repo.commit(&message).map_err(map_err)?;
                    Ok(GitActionResponse::Message {
                        text: Some(output),
                        refresh_snapshot: true,
                    })
                }
            }
        })
    }
}
