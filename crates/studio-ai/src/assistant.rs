use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, OpenOptions},
    io::Write,
    path::{Component, Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_CONTEXT_FILE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_CONTEXT_BYTES: usize = 8 * 1024 * 1024;
const MAX_CONVERSATIONS: usize = 500;
const CONVERSATION_SCHEMA: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AssistantMode {
    Ask,
    Analyze,
    Edit,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantContextItem {
    pub kind: String,
    pub path: String,
    pub line_start: Option<u64>,
    pub line_end: Option<u64>,
    pub sha256: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AssistantContext {
    pub workspace: PathBuf,
    pub items: Vec<AssistantContextItem>,
    pub bytes: usize,
    pub truncated_items: usize,
}

/// Reads only paths explicitly selected by the user. Symlinks and paths outside the workspace
/// are rejected, and both per-file and total context limits are enforced.
pub fn build_assistant_context(
    workspace: &Path,
    selections: &[(String, Option<(u64, u64)>)],
    max_bytes: usize,
) -> Result<AssistantContext, String> {
    let root = workspace
        .canonicalize()
        .map_err(|error| format!("workspace {}: {error}", workspace.display()))?;
    let budget = max_bytes.min(MAX_CONTEXT_BYTES);
    let mut used = 0usize;
    let mut truncated = 0usize;
    let mut items = Vec::new();
    for (relative, lines) in selections {
        let rel = Path::new(relative);
        if rel.is_absolute()
            || rel.components().any(|part| {
                matches!(
                    part,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(format!("context path escapes workspace: {relative}"));
        }
        let mut current = root.clone();
        for component in rel.components() {
            current.push(component);
            let metadata = fs::symlink_metadata(&current)
                .map_err(|error| format!("selected path {}: {error}", current.display()))?;
            if metadata.file_type().is_symlink() {
                return Err(format!("symlink context is not permitted: {relative}"));
            }
        }
        let canonical = current
            .canonicalize()
            .map_err(|error| format!("selected path {}: {error}", current.display()))?;
        if !canonical.starts_with(&root) {
            return Err(format!("context path escapes workspace: {relative}"));
        }
        let metadata = fs::metadata(&canonical)
            .map_err(|error| format!("selected path {}: {error}", canonical.display()))?;
        if !metadata.is_file() || metadata.len() > MAX_CONTEXT_FILE_BYTES {
            return Err(format!(
                "selected context must be a regular file no larger than {MAX_CONTEXT_FILE_BYTES} bytes: {relative}"
            ));
        }
        let bytes = fs::read(&canonical)
            .map_err(|error| format!("selected path {}: {error}", canonical.display()))?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| format!("selected file is not UTF-8 text: {relative}"))?;
        let (selected_text, line_start, line_end) = if let Some((start, end)) = lines {
            if *start == 0 || end < start {
                return Err(format!("invalid line selection for {relative}"));
            }
            let selected = text
                .lines()
                .enumerate()
                .filter(|(index, _)| (*index as u64 + 1) >= *start && (*index as u64 + 1) <= *end)
                .map(|(_, line)| line)
                .collect::<Vec<_>>()
                .join("\n");
            (
                selected,
                Some(*start),
                Some((*end).min(text.lines().count() as u64)),
            )
        } else {
            (text.to_owned(), None, None)
        };
        if used.saturating_add(selected_text.len()) > budget {
            truncated += 1;
            continue;
        }
        used += selected_text.len();
        let hash = Sha256::digest(&bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        items.push(AssistantContextItem {
            kind: classify_context_kind(rel),
            path: relative.clone(),
            line_start,
            line_end,
            sha256: hash,
            text: selected_text,
        });
    }
    Ok(AssistantContext {
        workspace: root,
        items,
        bytes: used,
        truncated_items: truncated,
    })
}

fn classify_context_kind(path: &Path) -> String {
    match path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "md" | "rst" | "txt" => "project_documentation".into(),
        "toml" | "lock" | "json" => "project_manifest_or_data".into(),
        "log" => "selected_log".into(),
        _ => "source_code".into(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchFile {
    pub relative_path: String,
    pub expected_sha256: String,
    pub replacement_utf8: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatchPlan {
    pub workspace: PathBuf,
    pub files: Vec<PatchFile>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PatchApplyError {
    InvalidPath(String),
    StaleFile(String),
    InvalidText(String),
    Io(String),
    RollbackFailed(String),
}
impl std::fmt::Display for PatchApplyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for PatchApplyError {}

pub fn preview_patch(plan: &PatchPlan) -> String {
    plan.files
        .iter()
        .map(|file| {
            format!(
                "--- a/{0}\n+++ b/{0}\n@@ proposed replacement @@\n{1}",
                file.relative_path, file.replacement_utf8
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Applies a user-approved replacement after prevalidating every target and its SHA256.
/// Original bytes are retained in memory and restored on any subsequent write failure.
pub fn apply_patch_plan(plan: &PatchPlan) -> Result<(), PatchApplyError> {
    if plan.files.is_empty() {
        return Ok(());
    }
    let root = plan
        .workspace
        .canonicalize()
        .map_err(|error| PatchApplyError::Io(format!("workspace: {error}")))?;
    let mut staged = Vec::<(PathBuf, Vec<u8>, Vec<u8>)>::new();
    let mut unique_paths = std::collections::HashSet::new();
    for file in &plan.files {
        let rel = Path::new(&file.relative_path);
        if rel.is_absolute()
            || rel.components().any(|part| {
                matches!(
                    part,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
            || rel.components().any(|part| part.as_os_str() == ".git")
        {
            return Err(PatchApplyError::InvalidPath(file.relative_path.clone()));
        }
        if !unique_paths.insert(rel.to_path_buf()) {
            return Err(PatchApplyError::InvalidPath(format!(
                "duplicate patch target: {}",
                file.relative_path
            )));
        }
        if file.replacement_utf8.len() as u64 > MAX_CONTEXT_FILE_BYTES
            || file.replacement_utf8.as_bytes().contains(&0)
        {
            return Err(PatchApplyError::InvalidText(file.relative_path.clone()));
        }
        let target = root.join(rel);
        let mut cursor = root.clone();
        for component in rel.components() {
            cursor.push(component);
            let meta = fs::symlink_metadata(&cursor)
                .map_err(|error| PatchApplyError::Io(format!("{}: {error}", cursor.display())))?;
            if meta.file_type().is_symlink() {
                return Err(PatchApplyError::InvalidPath(format!(
                    "symlink: {}",
                    file.relative_path
                )));
            }
        }
        let canonical = target
            .canonicalize()
            .map_err(|error| PatchApplyError::Io(format!("{}: {error}", target.display())))?;
        if !canonical.starts_with(&root) {
            return Err(PatchApplyError::InvalidPath(file.relative_path.clone()));
        }
        let metadata =
            fs::metadata(&canonical).map_err(|error| PatchApplyError::Io(error.to_string()))?;
        if !metadata.is_file() || metadata.len() > MAX_CONTEXT_FILE_BYTES {
            return Err(PatchApplyError::InvalidText(file.relative_path.clone()));
        }
        let original =
            fs::read(&canonical).map_err(|error| PatchApplyError::Io(error.to_string()))?;
        if std::str::from_utf8(&original).is_err() || original.contains(&0) {
            return Err(PatchApplyError::InvalidText(file.relative_path.clone()));
        }
        let hash = Sha256::digest(&original)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        if hash != file.expected_sha256 {
            return Err(PatchApplyError::StaleFile(file.relative_path.clone()));
        }
        staged.push((
            canonical,
            original,
            file.replacement_utf8.as_bytes().to_vec(),
        ));
    }
    // Recheck all hashes immediately before any write to detect changes after prevalidation.
    for (path, original, _) in &staged {
        let current = fs::read(path).map_err(|error| PatchApplyError::Io(error.to_string()))?;
        if current != *original {
            return Err(PatchApplyError::StaleFile(path.display().to_string()));
        }
    }
    for (changed, (path, original, replacement)) in staged.iter().enumerate() {
        let current = fs::read(path).map_err(|error| PatchApplyError::Io(error.to_string()))?;
        if current != *original {
            for (restore_path, restore_bytes, _) in staged[..changed].iter().rev() {
                atomic_restore(restore_path, restore_bytes).map_err(|rollback| {
                    PatchApplyError::RollbackFailed(format!(
                        "{}: {rollback}",
                        restore_path.display()
                    ))
                })?;
            }
            return Err(PatchApplyError::StaleFile(path.display().to_string()));
        }
        let temp = path.with_file_name(format!(
            ".specweave-patch-{}-{}.tmp",
            std::process::id(),
            changed
        ));
        let write_result = (|| -> Result<(), std::io::Error> {
            let mut file = OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&temp)?;
            file.write_all(replacement)?;
            file.sync_all()?;
            drop(file);
            replace_existing(&temp, path)?;
            Ok(())
        })();
        if let Err(error) = write_result {
            let _ = fs::remove_file(&temp);
            for (restore_path, restore_bytes, _) in staged[..changed].iter().rev() {
                if let Err(rollback) = atomic_restore(restore_path, restore_bytes) {
                    return Err(PatchApplyError::RollbackFailed(format!(
                        "{}: {rollback}; original write error: {error}",
                        restore_path.display()
                    )));
                }
            }
            return Err(PatchApplyError::Io(format!("{}: {error}", path.display())));
        }
        let _ = original;
    }
    Ok(())
}

fn atomic_restore(path: &Path, bytes: &[u8]) -> Result<(), std::io::Error> {
    let temp = path.with_file_name(format!(
        ".specweave-rollback-{}-{}.tmp",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    ));
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    replace_existing(&temp, path)
}

fn replace_existing(temp: &Path, target: &Path) -> Result<(), std::io::Error> {
    #[cfg(not(windows))]
    {
        return fs::rename(temp, target);
    }
    #[cfg(windows)]
    {
        if !target.exists() {
            return fs::rename(temp, target);
        }
        let backup = target.with_file_name(format!(
            ".specweave-replace-{}-{}.bak",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        if backup.exists() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::AlreadyExists,
                "refusing to overwrite an existing recovery backup",
            ));
        }
        fs::rename(target, &backup)?;
        match fs::rename(temp, target) {
            Ok(()) => {
                let _ = fs::remove_file(backup);
                Ok(())
            }
            Err(error) => {
                let _ = fs::rename(&backup, target);
                Err(error)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConversationMessage {
    pub role: String,
    pub content: String,
    pub timestamp_unix: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conversation {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub messages: Vec<ConversationMessage>,
    pub updated_unix: u64,
}
#[derive(Debug, Serialize, Deserialize)]
struct ConversationData {
    schema_version: u32,
    conversations: Vec<Conversation>,
}
pub struct ConversationStore {
    path: PathBuf,
    data: ConversationData,
}
impl ConversationStore {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, String> {
        let path = path.into();
        let data = if path.exists() {
            let bytes = fs::read(&path).map_err(|error| format!("{}: {error}", path.display()))?;
            let data: ConversationData = serde_json::from_slice(&bytes)
                .map_err(|error| format!("{}: {error}", path.display()))?;
            if data.schema_version != CONVERSATION_SCHEMA {
                return Err("unsupported conversation store schema".into());
            }
            data
        } else {
            ConversationData {
                schema_version: CONVERSATION_SCHEMA,
                conversations: Vec::new(),
            }
        };
        Ok(Self { path, data })
    }
    pub fn conversations(&self) -> &[Conversation] {
        &self.data.conversations
    }
    pub fn upsert(&mut self, mut conversation: Conversation) -> Result<(), String> {
        if conversation.messages.len() > 200 {
            conversation
                .messages
                .drain(..conversation.messages.len() - 200);
        }
        for message in &mut conversation.messages {
            if message.content.len() > 256 * 1024 {
                let mut boundary = 256 * 1024;
                while !message.content.is_char_boundary(boundary) {
                    boundary -= 1;
                }
                message.content.truncate(boundary);
            }
        }
        conversation.updated_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        for message in &mut conversation.messages {
            if message.timestamp_unix == 0 {
                message.timestamp_unix = conversation.updated_unix;
            }
        }
        if let Some(existing) = self.data.conversations.iter_mut().find(|item| {
            item.id == conversation.id && item.workspace_id == conversation.workspace_id
        }) {
            *existing = conversation;
        } else {
            self.data.conversations.push(conversation);
        }
        self.data
            .conversations
            .sort_by_key(|item| item.updated_unix);
        if self.data.conversations.len() > MAX_CONVERSATIONS {
            self.data
                .conversations
                .drain(..self.data.conversations.len() - MAX_CONVERSATIONS);
        }
        self.save()
    }
    pub fn delete(&mut self, workspace_id: &str, id: &str) -> Result<bool, String> {
        let len = self.data.conversations.len();
        self.data
            .conversations
            .retain(|item| item.workspace_id != workspace_id || item.id != id);
        if len != self.data.conversations.len() {
            self.save()?;
        }
        Ok(len != self.data.conversations.len())
    }
    fn save(&self) -> Result<(), String> {
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        fs::create_dir_all(parent).map_err(|error| format!("{}: {error}", parent.display()))?;
        let bytes = serde_json::to_vec_pretty(&self.data).map_err(|error| error.to_string())?;
        let temp = parent.join(format!(
            ".conversation-{}-{}.tmp",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        ));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temp)
            .map_err(|error| format!("{}: {error}", temp.display()))?;
        if let Err(error) = file.write_all(&bytes).and_then(|_| file.sync_all()) {
            drop(file);
            let _ = fs::remove_file(&temp);
            return Err(error.to_string());
        }
        drop(file);
        replace_existing(&temp, &self.path).map_err(|error| {
            let _ = fs::remove_file(&temp);
            format!("{}: {error}", self.path.display())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};
    static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);
    fn temp() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "specweave-ai-assistant-{}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            TEMP_COUNTER.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }
    fn hash(bytes: &[u8]) -> String {
        Sha256::digest(bytes)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect()
    }
    #[test]
    fn selected_context_is_bounded_and_stays_inside_workspace() {
        let root = temp();
        fs::write(root.join("source.rs"), "fn main() {}\n").unwrap();
        let context =
            build_assistant_context(&root, &[("source.rs".into(), Some((1, 1)))], 128).unwrap();
        assert_eq!(context.items[0].line_start, Some(1));
        assert_eq!(context.items[0].kind, "source_code");
        assert!(build_assistant_context(&root, &[("../outside".into(), None)], 128).is_err());
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn patch_requires_exact_hash_and_applies_only_explicit_utf8_replacement() {
        let root = temp();
        let path = root.join("a.rs");
        fs::write(&path, "old\n").unwrap();
        let plan = PatchPlan {
            workspace: root.clone(),
            files: vec![PatchFile {
                relative_path: "a.rs".into(),
                expected_sha256: hash(b"old\n"),
                replacement_utf8: "new\n".into(),
            }],
        };
        assert!(preview_patch(&plan).contains("new"));
        apply_patch_plan(&plan).unwrap();
        assert_eq!(fs::read_to_string(path).unwrap(), "new\n");
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn stale_patch_and_git_paths_are_rejected() {
        let root = temp();
        fs::write(root.join("a.rs"), "changed").unwrap();
        let stale = PatchPlan {
            workspace: root.clone(),
            files: vec![PatchFile {
                relative_path: "a.rs".into(),
                expected_sha256: hash(b"old"),
                replacement_utf8: "new".into(),
            }],
        };
        assert!(matches!(
            apply_patch_plan(&stale),
            Err(PatchApplyError::StaleFile(_))
        ));
        let traversal = PatchPlan {
            workspace: root.clone(),
            files: vec![PatchFile {
                relative_path: "../a".into(),
                expected_sha256: String::new(),
                replacement_utf8: String::new(),
            }],
        };
        assert!(matches!(
            apply_patch_plan(&traversal),
            Err(PatchApplyError::InvalidPath(_))
        ));
        let _ = fs::remove_dir_all(root);
    }
    #[test]
    fn conversations_are_workspace_scoped_and_persistent() {
        let root = temp();
        let path = root.join("conversations.json");
        let mut store = ConversationStore::open(&path).unwrap();
        store
            .upsert(Conversation {
                id: "c1".into(),
                workspace_id: "w1".into(),
                title: "Review".into(),
                messages: vec![ConversationMessage {
                    role: "user".into(),
                    content: "hello".into(),
                    timestamp_unix: 1,
                }],
                updated_unix: 0,
            })
            .unwrap();
        assert_eq!(
            ConversationStore::open(&path)
                .unwrap()
                .conversations()
                .len(),
            1
        );
        assert!(!store.delete("w2", "c1").unwrap());
        assert!(store.delete("w1", "c1").unwrap());
        let _ = fs::remove_dir_all(root);
    }
}
