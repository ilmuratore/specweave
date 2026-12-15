use std::{path::Path, process::Command};
use studio_core::{Result, StudioError, WorkspaceStatus};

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
    let origin = git(root_path, &["remote", "get-url", "origin"]).ok();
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
        &[
            "-c",
            "core.quotepath=false",
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
        ],
    )?;
    let mut modified = Vec::new();
    let mut staged = Vec::new();
    let mut untracked = Vec::new();
    for line in status.lines() {
        if line.len() < 4 {
            continue;
        }
        let state = &line[..2];
        let file = line[3..].to_owned();
        if state.contains('?') {
            untracked.push(file);
        } else {
            if state.as_bytes()[0] != b' ' {
                staged.push(file.clone());
            }
            if state.as_bytes()[1] != b' ' {
                modified.push(file);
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

#[cfg(test)]
mod tests {
    use super::inspect_git_workspace;
    use std::{
        fs,
        path::PathBuf,
        process::{Command, Stdio},
        time::{SystemTime, UNIX_EPOCH},
    };

    fn run_git(root: &PathBuf, args: &[&str]) {
        let output = Command::new("git")
            .arg("-C")
            .arg(root)
            .args(args)
            .stdout(Stdio::null())
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    #[test]
    fn reads_git_state_without_mutating_the_workspace() {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("studio-workspace-{}-{stamp}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        run_git(&root, &["init", "-q"]);
        run_git(&root, &["config", "user.name", "Studio Test"]);
        run_git(&root, &["config", "user.email", "studio@example.invalid"]);
        fs::write(root.join("tracked.txt"), "first\n").unwrap();
        run_git(&root, &["add", "tracked.txt"]);
        run_git(&root, &["commit", "-qm", "temporary fixture"]);
        fs::write(root.join("tracked.txt"), "changed\n").unwrap();
        fs::write(root.join("staged.txt"), "staged\n").unwrap();
        run_git(&root, &["add", "staged.txt"]);
        fs::write(root.join("untracked.txt"), "untracked\n").unwrap();
        let state = inspect_git_workspace(&root).unwrap();
        assert!(!state.branch.is_empty());
        assert_eq!(state.head_sha.len(), 40);
        assert!(state.modified.iter().any(|file| file == "tracked.txt"));
        assert!(state.staged.iter().any(|file| file == "staged.txt"));
        assert!(state.untracked.iter().any(|file| file == "untracked.txt"));
        fs::remove_dir_all(root).unwrap();
    }
}
