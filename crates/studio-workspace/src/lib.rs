use serde::{Deserialize, Serialize};
use std::{
    io::Read,
    path::{Component, Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::{self, Receiver, TryRecvError},
    },
    thread,
    time::{Duration, Instant},
};
use studio_core::{Result, StudioError, WorkspaceStatus};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitBranch {
    pub name: String,
    pub current: bool,
    pub upstream: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitChange {
    pub path: String,
    pub index_status: char,
    pub worktree_status: char,
    pub conflicted: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitCommit {
    pub sha: String,
    pub author: String,
    pub authored_at: String,
    pub subject: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GitRemote {
    pub name: String,
    pub fetch_url: String,
    pub push_url: String,
}

#[derive(Debug, Clone)]
pub struct GitRepository {
    root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitRemoteAction {
    Fetch { remote: String },
    Pull { remote: String, branch: String },
    Push { remote: String, branch: String },
    Clone { url: String, destination: PathBuf },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GitTaskEvent {
    Started { message: String },
    Completed(std::result::Result<String, String>),
    Cancelled,
    TimedOut,
}

/// A cancellable background Git remote operation. Output is returned to the
/// caller, never persisted or indexed by this service.
pub struct GitRemoteTask {
    events: Receiver<GitTaskEvent>,
    cancel: Arc<AtomicBool>,
}

impl GitRemoteTask {
    pub fn start(root: PathBuf, action: GitRemoteAction, timeout: Duration) -> Result<Self> {
        match &action {
            GitRemoteAction::Clone { .. } => {
                return Err(StudioError("Use start_clone for clone operations".into()));
            }
            GitRemoteAction::Fetch { remote } => validate_remote_name(remote)?,
            GitRemoteAction::Pull { remote, branch } | GitRemoteAction::Push { remote, branch } => {
                validate_remote_name(remote)?;
                validate_branch_name(&root, branch)?;
            }
        }
        Self::spawn(Some(root), action, timeout)
    }

    pub fn start_clone(url: String, destination: PathBuf, timeout: Duration) -> Result<Self> {
        reject_http_userinfo(&url)?;
        if destination.exists() {
            return Err(StudioError("Clone destination already exists".into()));
        }
        Self::spawn(None, GitRemoteAction::Clone { url, destination }, timeout)
    }

    fn spawn(root: Option<PathBuf>, action: GitRemoteAction, timeout: Duration) -> Result<Self> {
        let (sender, events) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        thread::Builder::new()
            .name("specweave-git-remote".into())
            .spawn(move || {
                let description = match &action {
                    GitRemoteAction::Fetch { .. } => "Fetching remote…",
                    GitRemoteAction::Pull { .. } => "Pulling remote changes…",
                    GitRemoteAction::Push { .. } => "Pushing requested branch…",
                    GitRemoteAction::Clone { .. } => "Cloning repository…",
                };
                let _ = sender.send(GitTaskEvent::Started {
                    message: description.into(),
                });
                let result = run_remote_child(root.as_deref(), &action, timeout, &worker_cancel);
                let event = match result {
                    RemoteChildResult::Completed(result) => GitTaskEvent::Completed(result),
                    RemoteChildResult::Cancelled => GitTaskEvent::Cancelled,
                    RemoteChildResult::TimedOut => GitTaskEvent::TimedOut,
                };
                let _ = sender.send(event);
            })
            .map_err(|error| StudioError(format!("Cannot start Git operation worker: {error}")))?;
        Ok(Self { events, cancel })
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Release);
    }

    pub fn try_recv(&self) -> std::result::Result<GitTaskEvent, TryRecvError> {
        self.events.try_recv()
    }
}

enum RemoteChildResult {
    Completed(std::result::Result<String, String>),
    Cancelled,
    TimedOut,
}

fn run_remote_child(
    root: Option<&Path>,
    action: &GitRemoteAction,
    timeout: Duration,
    cancel: &AtomicBool,
) -> RemoteChildResult {
    let mut command = Command::new("git");
    if let Some(root) = root {
        command.arg("-C").arg(root);
    }
    match action {
        GitRemoteAction::Fetch { remote } => {
            command.args(["fetch", "--progress", "--", remote]);
        }
        GitRemoteAction::Pull { remote, branch } => {
            command.args(["pull", "--no-rebase", "--progress", "--", remote, branch]);
        }
        GitRemoteAction::Push { remote, branch } => {
            command.args(["push", "--progress", "--", remote, branch]);
        }
        GitRemoteAction::Clone { url, destination } => {
            command.args(["clone", "--progress", "--", url]);
            command.arg(destination);
        }
    }
    command.stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => {
            return RemoteChildResult::Completed(Err(format!("Cannot start Git: {error}")));
        }
    };
    let stdout = child.stdout.take().map(read_bounded_output);
    let stderr = child.stderr.take().map(read_bounded_output);
    let started = Instant::now();
    let status = loop {
        if cancel.load(Ordering::Acquire) {
            stop_child(&mut child);
            return RemoteChildResult::Cancelled;
        }
        if started.elapsed() >= timeout {
            stop_child(&mut child);
            return RemoteChildResult::TimedOut;
        }
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(40)),
            Err(error) => {
                stop_child(&mut child);
                return RemoteChildResult::Completed(Err(format!("Git wait failed: {error}")));
            }
        }
    };
    let stdout = stdout
        .and_then(|reader| reader.join().ok())
        .unwrap_or_default();
    let stderr = stderr
        .and_then(|reader| reader.join().ok())
        .unwrap_or_default();
    let output = if status.success() { stdout } else { stderr };
    let message = redact_output(&String::from_utf8_lossy(&output));
    if status.success() {
        RemoteChildResult::Completed(Ok(message))
    } else {
        RemoteChildResult::Completed(Err(if message.trim().is_empty() {
            format!("Git exited with status {status}")
        } else {
            message
        }))
    }
}

fn read_bounded_output<R: Read + Send + 'static>(mut reader: R) -> thread::JoinHandle<Vec<u8>> {
    thread::spawn(move || {
        const MAX_CAPTURE_BYTES: usize = 1_048_576;
        let mut captured = Vec::new();
        let mut buffer = [0; 8192];
        loop {
            match reader.read(&mut buffer) {
                Ok(0) | Err(_) => break,
                Ok(count) => {
                    let remaining = MAX_CAPTURE_BYTES.saturating_sub(captured.len());
                    captured.extend_from_slice(&buffer[..count.min(remaining)]);
                }
            }
        }
        captured
    })
}

fn stop_child(child: &mut Child) {
    let _ = child.kill();
    let _ = child.wait();
}

fn redact_output(output: &str) -> String {
    output
        .split_inclusive(char::is_whitespace)
        .map(|part| {
            let Some(start) = part.find("https://").or_else(|| part.find("http://")) else {
                return part.to_owned();
            };
            let (prefix, url) = part.split_at(start);
            let leading_len = url
                .char_indices()
                .find(|(_, ch)| !matches!(ch, '\'' | '"' | '(' | '[' | '<'))
                .map_or(url.len(), |(index, _)| index);
            let (leading, url) = url.split_at(leading_len);
            let trailing_len = url
                .char_indices()
                .rev()
                .find(|(_, ch)| !matches!(ch, '\'' | '"' | ')' | ']' | '>' | ',' | ';'))
                .map_or(0, |(index, ch)| index + ch.len_utf8());
            let (url, trailing) = url.split_at(trailing_len);
            format!(
                "{prefix}{leading}{}{trailing}",
                redact_http_userinfo(url.to_owned())
            )
        })
        .collect()
}

impl GitRepository {
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let root = PathBuf::from(git(path.as_ref(), &["rev-parse", "--show-toplevel"])?);
        Ok(Self { root })
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    pub fn branches(&self) -> Result<Vec<GitBranch>> {
        let output = git(
            &self.root,
            &[
                "branch",
                "--all",
                "--format=%(refname:short)%09%(HEAD)%09%(upstream:short)",
            ],
        )?;
        Ok(output
            .lines()
            .filter_map(|line| {
                let mut fields = line.splitn(3, '\t');
                Some(GitBranch {
                    name: fields.next()?.to_owned(),
                    current: fields.next()? == "*",
                    upstream: fields
                        .next()
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned),
                })
            })
            .collect())
    }
    pub fn changes(&self) -> Result<Vec<GitChange>> {
        let output = git(
            &self.root,
            &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        )?;
        Ok(parse_porcelain_status(&output))
    }
    pub fn diff(&self, relative_path: &Path, staged: bool) -> Result<String> {
        let path = self.safe_relative(relative_path)?;
        let mut args = vec!["diff", "--no-ext-diff", "--no-color"];
        if staged {
            args.push("--cached");
        }
        args.push("--");
        let path = path
            .to_str()
            .ok_or_else(|| StudioError("Git path is not valid UTF-8".into()))?;
        args.push(path);
        git(&self.root, &args)
    }
    pub fn stage(&self, paths: &[PathBuf]) -> Result<()> {
        self.path_operation("add", paths)
    }
    pub fn unstage(&self, paths: &[PathBuf]) -> Result<()> {
        self.path_operation("restore --staged", paths)
    }
    fn path_operation(&self, operation: &str, paths: &[PathBuf]) -> Result<()> {
        if paths.is_empty() {
            return Err(StudioError("At least one explicit path is required".into()));
        }
        let mut command = Command::new("git");
        command.arg("-C").arg(&self.root);
        if operation == "add" {
            command.arg("add").arg("--");
        } else {
            command.args(["restore", "--staged", "--"]);
        }
        for path in paths {
            command.arg(self.safe_relative(path)?);
        }
        let output = command
            .output()
            .map_err(|error| StudioError(format!("Cannot start Git: {error}")))?;
        if !output.status.success() {
            return Err(StudioError(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        Ok(())
    }
    fn safe_relative(&self, path: &Path) -> Result<PathBuf> {
        if path.as_os_str().is_empty()
            || path.is_absolute()
            || path.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(StudioError(
                "Git operation requires a non-empty relative path inside the repository".into(),
            ));
        }
        Ok(path.to_path_buf())
    }
    pub fn commit(&self, message: &str) -> Result<String> {
        if message.trim().is_empty() {
            return Err(StudioError("Commit message cannot be empty".into()));
        }
        git(&self.root, &["commit", "-m", message])
    }
    pub fn history(&self, limit: usize) -> Result<Vec<GitCommit>> {
        let limit = limit.clamp(1, 1000).to_string();
        let output = git(
            &self.root,
            &[
                "log",
                &format!("-n{limit}"),
                "--format=%H%x09%an%x09%aI%x09%s",
            ],
        )?;
        Ok(output
            .lines()
            .filter_map(|line| {
                let mut f = line.splitn(4, '\t');
                Some(GitCommit {
                    sha: f.next()?.to_owned(),
                    author: f.next()?.to_owned(),
                    authored_at: f.next()?.to_owned(),
                    subject: f.next()?.to_owned(),
                })
            })
            .collect())
    }
    pub fn fetch(&self, remote: &str) -> Result<String> {
        git(&self.root, &["fetch", remote])
    }
    pub fn pull(&self, remote: &str, branch: &str) -> Result<String> {
        validate_remote_name(remote)?;
        validate_branch_name(&self.root, branch)?;
        git(&self.root, &["pull", "--no-rebase", "--", remote, branch])
    }
    pub fn push(&self, remote: &str, branch: &str) -> Result<String> {
        validate_remote_name(remote)?;
        validate_branch_name(&self.root, branch)?;
        git(&self.root, &["push", "--", remote, branch])
    }
    pub fn switch_branch(&self, branch: &str) -> Result<String> {
        validate_branch_name(&self.root, branch)?;
        git(&self.root, &["switch", "--", branch])
    }
    pub fn create_branch(&self, branch: &str) -> Result<String> {
        validate_branch_name(&self.root, branch)?;
        git(&self.root, &["switch", "--create", branch])
    }
    pub fn remotes(&self) -> Result<Vec<GitRemote>> {
        let output = git(&self.root, &["remote"])?;
        output
            .lines()
            .filter(|name| !name.is_empty())
            .map(|name| {
                Ok(GitRemote {
                    name: name.into(),
                    fetch_url: redact_http_userinfo(git(&self.root, &["remote", "get-url", name])?),
                    push_url: redact_http_userinfo(git(
                        &self.root,
                        &["remote", "get-url", "--push", name],
                    )?),
                })
            })
            .collect()
    }
    pub fn add_remote(&self, name: &str, url: &str) -> Result<String> {
        validate_remote_name(name)?;
        reject_http_userinfo(url)?;
        git(&self.root, &["remote", "add", name, url])
    }
    pub fn set_remote_url(&self, name: &str, url: &str) -> Result<String> {
        validate_remote_name(name)?;
        reject_http_userinfo(url)?;
        git(&self.root, &["remote", "set-url", name, url])
    }
    pub fn remove_remote(&self, name: &str) -> Result<String> {
        validate_remote_name(name)?;
        git(&self.root, &["remote", "remove", name])
    }
    pub fn clone_repository(url: &str, destination: &Path) -> Result<String> {
        reject_http_userinfo(url)?;
        if destination.exists() {
            return Err(StudioError("Clone destination already exists".into()));
        }
        let output = Command::new("git")
            .args(["clone", "--", url])
            .arg(destination)
            .output()
            .map_err(|error| StudioError(format!("Cannot start Git: {error}")))?;
        if !output.status.success() {
            return Err(StudioError(
                String::from_utf8_lossy(&output.stderr).trim().to_owned(),
            ));
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }
}

fn reject_http_userinfo(url: &str) -> Result<()> {
    let lower = url.to_ascii_lowercase();
    if (lower.starts_with("https://") || lower.starts_with("http://"))
        && url
            .split_once("://")
            .and_then(|(_, rest)| rest.split('/').next())
            .is_some_and(|authority| authority.contains('@'))
    {
        return Err(StudioError("Do not embed HTTP credentials in repository URLs; use the configured Git credential manager.".into()));
    }
    Ok(())
}

fn validate_remote_name(name: &str) -> Result<()> {
    if name.is_empty() || name.starts_with('-') || name.chars().any(char::is_control) {
        return Err(StudioError("Invalid Git remote name".into()));
    }
    Ok(())
}

fn validate_branch_name(root: &Path, branch: &str) -> Result<()> {
    if branch.is_empty() || branch.starts_with('-') || branch.chars().any(char::is_control) {
        return Err(StudioError("Invalid Git branch name".into()));
    }
    let ref_name = format!("refs/heads/{branch}");
    git(root, &["check-ref-format", &ref_name]).map(|_| ())
}

fn redact_http_userinfo(url: String) -> String {
    let Some((scheme, rest)) = url.split_once("://") else {
        return url;
    };
    if scheme.eq_ignore_ascii_case("https") || scheme.eq_ignore_ascii_case("http") {
        let boundary = rest.find('/').unwrap_or(rest.len());
        if let Some(at) = rest[..boundary].rfind('@') {
            return format!("{}://REDACTED@{}", scheme, &rest[at + 1..]);
        }
    }
    url
}

fn git(path: &Path, args: &[&str]) -> Result<String> {
    let output = Command::new("git")
        .arg("-C")
        .arg(path)
        .args(args)
        .output()
        .map_err(|error| StudioError(format!("Impossibile avviare Git: {error}")))?;
    if !output.status.success() {
        return Err(StudioError(
            String::from_utf8_lossy(&output.stderr).trim().to_owned(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn parse_porcelain_status(output: &str) -> Vec<GitChange> {
    let entries: Vec<&str> = output.split('\0').collect();
    let mut changes = Vec::new();
    let mut index = 0;
    while index < entries.len() {
        let entry = entries[index];
        index += 1;
        if entry.len() < 4 || !entry.is_char_boundary(3) {
            continue;
        }
        let index_status = entry.as_bytes()[0] as char;
        let worktree_status = entry.as_bytes()[1] as char;
        changes.push(GitChange {
            path: entry[3..].to_owned(),
            index_status,
            worktree_status,
            conflicted: matches!(
                (index_status, worktree_status),
                ('U', _) | (_, 'U') | ('A', 'A') | ('D', 'D')
            ),
        });
        if matches!(index_status, 'R' | 'C') || matches!(worktree_status, 'R' | 'C') {
            index += 1;
        }
    }
    changes
}

pub fn inspect_git_workspace(path: impl AsRef<Path>) -> Result<WorkspaceStatus> {
    let selected = path.as_ref();
    let root = git(selected, &["rev-parse", "--show-toplevel"])?;
    let root_path = Path::new(&root);
    let branch = git(root_path, &["branch", "--show-current"]).unwrap_or_default();
    let branch = if branch.is_empty() {
        "(detached)".to_owned()
    } else {
        branch
    };
    let head_sha = git(root_path, &["rev-parse", "HEAD"])?;
    let origin = git(root_path, &["remote", "get-url", "origin"])
        .ok()
        .map(redact_http_userinfo);
    let upstream = git(
        root_path,
        &[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ],
    )
    .ok();
    let (ahead, behind) = upstream
        .as_ref()
        .and_then(|_| {
            let line = git(
                root_path,
                &["rev-list", "--left-right", "--count", "HEAD...@{upstream}"],
            )
            .ok()?;
            let mut values = line
                .split_whitespace()
                .filter_map(|value| value.parse::<u64>().ok());
            Some((values.next()?, values.next()?))
        })
        .map_or((None, None), |(ahead, behind)| (Some(ahead), Some(behind)));
    let status = git(
        root_path,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
    )?;
    let mut modified = Vec::new();
    let mut staged = Vec::new();
    let mut untracked = Vec::new();
    for change in parse_porcelain_status(&status) {
        if change.index_status == '?' || change.worktree_status == '?' {
            let file = change.path;
            untracked.push(file);
        } else {
            if change.index_status != ' ' {
                staged.push(change.path.clone());
            }
            if change.worktree_status != ' ' {
                modified.push(change.path);
            }
        }
    }
    Ok(WorkspaceStatus {
        root,
        branch,
        head_sha,
        origin,
        upstream,
        ahead,
        behind,
        modified,
        staged,
        untracked,
    })
}
