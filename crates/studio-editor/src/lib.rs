use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
};

pub const DEFAULT_MAX_EDITOR_BYTES: u64 = 8 * 1024 * 1024;
const DEFAULT_EXCLUDED_FILE_EXTENSIONS: &[&str] = &[
    "exe", "dll", "sys", "so", "dylib", "obj", "lib", "pdb", "class", "jar", "bin", "elf", "pe",
];

struct TempPathGuard {
    path: PathBuf,
    armed: bool,
}
impl TempPathGuard {
    fn new(path: PathBuf) -> Self {
        Self { path, armed: true }
    }
    fn disarm(&mut self) {
        self.armed = false;
    }
}
impl Drop for TempPathGuard {
    fn drop(&mut self) {
        if self.armed {
            let _ = fs::remove_file(&self.path);
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditorError {
    Io(String),
    OutsideWorkspace,
    SymlinkNotFollowed,
    TooLarge { size: u64, limit: u64 },
    BinaryContent,
    InvalidUtf8,
    MixedLineEndings,
    UnsupportedFormat,
    ExternalModification,
    InvalidLine(usize),
}

impl std::fmt::Display for EditorError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(error) => write!(formatter, "filesystem error: {error}"),
            Self::OutsideWorkspace => write!(formatter, "path is outside the workspace"),
            Self::SymlinkNotFollowed => {
                write!(formatter, "symbolic links and junctions are not followed")
            }
            Self::TooLarge { size, limit } => {
                write!(formatter, "file size {size} exceeds editor limit {limit}")
            }
            Self::BinaryContent => write!(formatter, "binary content is not editable as text"),
            Self::InvalidUtf8 => write!(formatter, "file is not valid UTF-8"),
            Self::MixedLineEndings => write!(
                formatter,
                "mixed line endings are not supported for safe round-trip"
            ),
            Self::UnsupportedFormat => {
                write!(formatter, "this file type is not enabled for text editing")
            }
            Self::ExternalModification => write!(
                formatter,
                "file changed outside the editor; save was refused"
            ),
            Self::InvalidLine(line) => write!(formatter, "line {line} is outside the document"),
        }
    }
}

impl std::error::Error for EditorError {}

impl From<std::io::Error> for EditorError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    Directory,
    File,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceEntry {
    pub name: String,
    pub relative_path: PathBuf,
    pub kind: EntryKind,
    pub size_bytes: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct WorkspaceExplorer {
    root: PathBuf,
    excluded_names: HashSet<String>,
    max_entries: usize,
    excluded_extensions: HashSet<String>,
}

impl WorkspaceExplorer {
    pub fn new(
        root: impl AsRef<Path>,
        excluded_names: impl IntoIterator<Item = String>,
    ) -> Result<Self, EditorError> {
        let root = fs::canonicalize(root)?;
        if !root.is_dir() {
            return Err(EditorError::OutsideWorkspace);
        }
        Ok(Self {
            root,
            excluded_names: excluded_names.into_iter().collect(),
            max_entries: 100_000,
            excluded_extensions: DEFAULT_EXCLUDED_FILE_EXTENSIONS
                .iter()
                .map(|extension| (*extension).to_owned())
                .collect(),
        })
    }

    pub fn with_excluded_extensions(
        mut self,
        extensions: impl IntoIterator<Item = String>,
    ) -> Self {
        self.excluded_extensions.extend(
            extensions
                .into_iter()
                .map(|extension| extension.trim_start_matches('.').to_ascii_lowercase()),
        );
        self
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Lists one level only. Child directories are enumerated on demand by the caller.
    pub fn list(&self, relative_directory: &Path) -> Result<Vec<WorkspaceEntry>, EditorError> {
        let directory = self.safe_path(relative_directory, true)?;
        if !directory.is_dir() {
            return Err(EditorError::OutsideWorkspace);
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(directory)? {
            if entries.len() >= self.max_entries {
                break;
            }
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if self.excluded_names.contains(&name) {
                continue;
            }
            let file_type = entry.file_type()?;
            if file_type.is_symlink() || is_link_or_reparse(&fs::symlink_metadata(entry.path())?) {
                continue;
            }
            let kind = if file_type.is_dir() {
                EntryKind::Directory
            } else if file_type.is_file() {
                if entry
                    .path()
                    .extension()
                    .and_then(|extension| extension.to_str())
                    .is_some_and(|extension| {
                        self.excluded_extensions
                            .contains(&extension.to_ascii_lowercase())
                    })
                {
                    continue;
                }
                EntryKind::File
            } else {
                continue;
            };
            let path = entry.path();
            let relative_path = path
                .strip_prefix(&self.root)
                .map_err(|_| EditorError::OutsideWorkspace)?
                .to_path_buf();
            let size_bytes = if kind == EntryKind::File {
                Some(entry.metadata()?.len())
            } else {
                None
            };
            entries.push(WorkspaceEntry {
                name,
                relative_path,
                kind,
                size_bytes,
            });
        }
        entries.sort_by(|left, right| {
            (left.kind != EntryKind::Directory)
                .cmp(&(right.kind != EntryKind::Directory))
                .then_with(|| left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        Ok(entries)
    }

    pub fn open_file(
        &self,
        relative_path: &Path,
        max_bytes: u64,
    ) -> Result<EditorDocument, EditorError> {
        let path = self.safe_path(relative_path, false)?;
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| {
                self.excluded_extensions
                    .contains(&extension.to_ascii_lowercase())
            })
        {
            return Err(EditorError::UnsupportedFormat);
        }
        EditorDocument::open(path, relative_path.to_path_buf(), max_bytes)
    }

    fn safe_path(&self, relative: &Path, directory: bool) -> Result<PathBuf, EditorError> {
        if relative.is_absolute()
            || relative.components().any(|component| {
                matches!(
                    component,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(EditorError::OutsideWorkspace);
        }
        let joined = self.root.join(relative);
        let mut cursor = self.root.clone();
        for component in relative.components() {
            if let Component::Normal(segment) = component {
                cursor.push(segment);
                let metadata = fs::symlink_metadata(&cursor)?;
                if is_link_or_reparse(&metadata) {
                    return Err(EditorError::SymlinkNotFollowed);
                }
            }
        }
        let canonical = fs::canonicalize(joined)?;
        if !canonical.starts_with(&self.root) || (directory && !canonical.is_dir()) {
            return Err(EditorError::OutsideWorkspace);
        }
        Ok(canonical)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LineEnding {
    Lf,
    CrLf,
    Cr,
    Mixed,
    None,
}

#[derive(Debug, Clone)]
pub struct EditorDocument {
    pub path: PathBuf,
    pub relative_path: PathBuf,
    pub text: String,
    saved_text: String,
    original_hash: String,
    line_ending: LineEnding,
    conversion: Option<LineEnding>,
    bom: bool,
    pub language: String,
}

impl EditorDocument {
    pub fn open(
        path: PathBuf,
        relative_path: PathBuf,
        max_bytes: u64,
    ) -> Result<Self, EditorError> {
        let metadata = fs::metadata(&path)?;
        if metadata.len() > max_bytes {
            return Err(EditorError::TooLarge {
                size: metadata.len(),
                limit: max_bytes,
            });
        }
        let bytes = fs::read(&path)?;
        if bytes.len() as u64 > max_bytes {
            return Err(EditorError::TooLarge {
                size: bytes.len() as u64,
                limit: max_bytes,
            });
        }
        if bytes.contains(&0) {
            return Err(EditorError::BinaryContent);
        }
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !matches!(
            extension.as_str(),
            "" | "txt"
                | "rs"
                | "toml"
                | "md"
                | "markdown"
                | "log"
                | "json"
                | "yaml"
                | "yml"
                | "xml"
                | "html"
                | "htm"
                | "csv"
                | "ps1"
                | "py"
                | "c"
                | "h"
                | "cc"
                | "cpp"
                | "hpp"
                | "asm"
                | "s"
                | "sh"
                | "properties"
                | "ini"
        ) {
            return Err(EditorError::UnsupportedFormat);
        }
        let original_hash = digest(&bytes);
        let bom = bytes.starts_with(&[0xEF, 0xBB, 0xBF]);
        let body = if bom { &bytes[3..] } else { &bytes[..] };
        let decoded = std::str::from_utf8(body).map_err(|_| EditorError::InvalidUtf8)?;
        let line_ending = detect_line_endings(decoded);
        let text = decoded.replace("\r\n", "\n").replace('\r', "\n");
        let language = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or("txt")
            .to_ascii_lowercase();
        Ok(Self {
            path,
            relative_path,
            saved_text: text.clone(),
            text,
            original_hash,
            line_ending,
            conversion: None,
            bom,
            language,
        })
    }

    pub fn is_dirty(&self) -> bool {
        self.text != self.saved_text || self.conversion.is_some()
    }
    pub fn is_read_only(&self) -> bool {
        self.line_ending == LineEnding::Mixed && self.conversion.is_none()
    }
    pub fn line_ending_description(&self) -> &'static str {
        match self.conversion.unwrap_or(self.line_ending) {
            LineEnding::Lf => "LF",
            LineEnding::CrLf => "CRLF",
            LineEnding::Cr => "CR",
            LineEnding::Mixed => "Mixed (read-only)",
            LineEnding::None => "None",
        }
    }
    pub fn convert_mixed_line_endings(&mut self, target: LineEnding) -> bool {
        if self.line_ending != LineEnding::Mixed
            || !matches!(target, LineEnding::Lf | LineEnding::CrLf)
        {
            return false;
        }
        self.conversion = Some(target);
        true
    }
    pub fn has_external_change(&self) -> bool {
        fs::read(&self.path)
            .map(|bytes| digest(&bytes) != self.original_hash)
            .unwrap_or(true)
    }
    pub fn line_count(&self) -> usize {
        self.text.bytes().filter(|byte| *byte == b'\n').count() + 1
    }

    pub fn find(&self, needle: &str, from: usize) -> Option<usize> {
        if needle.is_empty() {
            return None;
        }
        self.text
            .get(from..)?
            .find(needle)
            .map(|offset| from + offset)
    }

    pub fn replace_all(&mut self, needle: &str, replacement: &str) -> usize {
        if needle.is_empty() {
            return 0;
        }
        let count = self.text.matches(needle).count();
        if count > 0 {
            self.text = self.text.replace(needle, replacement);
        }
        count
    }

    pub fn offset_of_line(&self, one_based_line: usize) -> Result<usize, EditorError> {
        if one_based_line == 0 {
            return Err(EditorError::InvalidLine(one_based_line));
        }
        self.text
            .split_inclusive('\n')
            .take(one_based_line - 1)
            .map(str::len)
            .try_fold(0usize, |total, length| {
                total
                    .checked_add(length)
                    .ok_or(EditorError::InvalidLine(one_based_line))
            })
            .and_then(|offset| {
                if one_based_line <= self.line_count() {
                    Ok(offset)
                } else {
                    Err(EditorError::InvalidLine(one_based_line))
                }
            })
    }

    pub fn save(&mut self) -> Result<(), EditorError> {
        if self.is_read_only() {
            if self.text != self.saved_text {
                return Err(EditorError::MixedLineEndings);
            }
            return if self.has_external_change() {
                Err(EditorError::ExternalModification)
            } else {
                Ok(())
            };
        }
        let existing = fs::read(&self.path)?;
        if digest(&existing) != self.original_hash {
            return Err(EditorError::ExternalModification);
        }
        let ending = match self.conversion.unwrap_or(self.line_ending) {
            LineEnding::Lf => "\n",
            LineEnding::CrLf => "\r\n",
            LineEnding::Cr => "\r",
            LineEnding::Mixed => return Err(EditorError::MixedLineEndings),
            LineEnding::None => "\n",
        };
        let mut bytes = if ending == "\n" {
            self.text.as_bytes().to_vec()
        } else {
            self.text.replace('\n', ending).into_bytes()
        };
        if self.bom {
            bytes.splice(0..0, [0xEF, 0xBB, 0xBF]);
        }
        let parent = self.path.parent().ok_or(EditorError::OutsideWorkspace)?;
        let name = self
            .path
            .file_name()
            .ok_or(EditorError::OutsideWorkspace)?
            .to_string_lossy();
        let nonce = format!(
            "{}-{}-{}",
            std::process::id(),
            digest(self.text.as_bytes()),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos()
        );
        let temporary = parent.join(format!(".{name}.specweave-{nonce}.tmp"));
        let backup = parent.join(format!(".{name}.specweave-{nonce}.bak"));
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        let mut temporary_guard = TempPathGuard::new(temporary.clone());
        file.write_all(&bytes)?;
        file.sync_all()?;
        drop(file);
        let latest = fs::read(&self.path)?;
        if digest(&latest) != self.original_hash {
            return Err(EditorError::ExternalModification);
        }
        fs::rename(&self.path, &backup)?;
        let mut backup_guard = TempPathGuard::new(backup.clone());
        if let Err(error) = fs::rename(&temporary, &self.path) {
            if fs::rename(&backup, &self.path).is_ok() {
                backup_guard.disarm();
            }
            return Err(EditorError::Io(error.to_string()));
        }
        temporary_guard.disarm();
        if fs::remove_file(&backup).is_ok() {
            backup_guard.disarm();
        }
        self.original_hash = digest(&bytes);
        self.saved_text.clone_from(&self.text);
        self.line_ending = self.conversion.take().unwrap_or_else(|| {
            if self.text.contains('\n') && self.line_ending == LineEnding::None {
                LineEnding::Lf
            } else {
                self.line_ending
            }
        });
        Ok(())
    }
}

fn detect_line_endings(text: &str) -> LineEnding {
    let bytes = text.as_bytes();
    let (mut lf, mut crlf, mut cr) = (false, false, false);
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'\r' if bytes.get(index + 1) == Some(&b'\n') => {
                crlf = true;
                index += 2;
            }
            b'\r' => {
                cr = true;
                index += 1;
            }
            b'\n' => {
                lf = true;
                index += 1;
            }
            _ => index += 1,
        }
    }
    match (lf, crlf, cr) {
        (false, false, false) => LineEnding::None,
        (true, false, false) => LineEnding::Lf,
        (false, true, false) => LineEnding::CrLf,
        (false, false, true) => LineEnding::Cr,
        _ => LineEnding::Mixed,
    }
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn is_link_or_reparse(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        metadata.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    {
        metadata.file_type().is_symlink()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LspError {
    Io(String),
    Protocol(String),
    Timeout,
    Server(String),
}
impl std::fmt::Display for LspError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => write!(f, "LSP process error: {e}"),
            Self::Protocol(e) => write!(f, "LSP protocol error: {e}"),
            Self::Timeout => write!(f, "LSP response timed out"),
            Self::Server(e) => write!(f, "LSP server error: {e}"),
        }
    }
}
impl std::error::Error for LspError {}

pub struct LspClient {
    child: std::process::Child,
    stdin: std::process::ChildStdin,
    messages: std::sync::mpsc::Receiver<serde_json::Value>,
    next_id: u64,
    diagnostics: Vec<serde_json::Value>,
    server_capabilities: serde_json::Value,
    stopped: bool,
}

impl LspClient {
    pub fn start(server: impl AsRef<std::ffi::OsStr>, workspace: &Path) -> Result<Self, LspError> {
        use std::{
            process::{Command, Stdio},
            sync::mpsc,
        };
        let mut child = Command::new(server)
            .current_dir(workspace)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| LspError::Io(error.to_string()))?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| LspError::Io("server stdin unavailable".into()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| LspError::Io("server stdout unavailable".into()))?;
        let (sender, messages) = mpsc::channel();
        std::thread::Builder::new()
            .name("specweave-lsp-reader".into())
            .spawn(move || read_lsp_messages(stdout, sender))
            .map_err(|error| LspError::Io(error.to_string()))?;
        let mut client = Self {
            child,
            stdin,
            messages,
            next_id: 0,
            diagnostics: Vec::new(),
            server_capabilities: serde_json::Value::Null,
            stopped: false,
        };
        let root_uri = file_uri(workspace)?;
        let initialized = client.request("initialize", serde_json::json!({
            "processId": std::process::id(), "rootUri": root_uri, "rootPath": workspace,
            "capabilities": {"textDocument": {"hover": {"contentFormat": ["markdown", "plaintext"]}, "definition": {}, "completion": {"completionItem": {"snippetSupport": false}}, "publishDiagnostics": {}}},
            "initializationOptions": {"cargo": {"buildScripts": {"enable": false}}, "procMacro": {"enable": false}},
            "clientInfo": {"name": "SpecWeave Studio", "version": env!("CARGO_PKG_VERSION")},
            "workspaceFolders": [{"uri": root_uri, "name": workspace.file_name().unwrap_or_default().to_string_lossy()}]
        }))?;
        client.server_capabilities = initialized
            .get("capabilities")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        client.notify("initialized", serde_json::json!({}))?;
        Ok(client)
    }

    pub fn open_document(
        &mut self,
        path: &Path,
        language: &str,
        version: i64,
        text: &str,
    ) -> Result<(), LspError> {
        self.notify("textDocument/didOpen", serde_json::json!({"textDocument": {"uri": file_uri(path)?, "languageId": language, "version": version, "text": text}}))
    }

    pub fn change_document(
        &mut self,
        path: &Path,
        version: i64,
        text: &str,
    ) -> Result<(), LspError> {
        self.notify("textDocument/didChange", serde_json::json!({"textDocument": {"uri": file_uri(path)?, "version": version}, "contentChanges": [{"text": text}]}))
    }

    pub fn completion(
        &mut self,
        uri: &str,
        line: u32,
        character: u32,
    ) -> Result<serde_json::Value, LspError> {
        self.request("textDocument/completion", serde_json::json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}}))
    }

    pub fn hover(
        &mut self,
        uri: &str,
        line: u32,
        character: u32,
    ) -> Result<serde_json::Value, LspError> {
        self.request("textDocument/hover", serde_json::json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}}))
    }

    pub fn definition(
        &mut self,
        uri: &str,
        line: u32,
        character: u32,
    ) -> Result<serde_json::Value, LspError> {
        self.request("textDocument/definition", serde_json::json!({"textDocument": {"uri": uri}, "position": {"line": line, "character": character}}))
    }

    pub fn take_diagnostics(&mut self) -> Vec<serde_json::Value> {
        std::mem::take(&mut self.diagnostics)
    }

    pub fn wait_for_diagnostics(
        &mut self,
        uri: &str,
        timeout: std::time::Duration,
    ) -> Result<Option<serde_json::Value>, LspError> {
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if let Some(position) = self.diagnostics.iter().position(|message| {
                message
                    .pointer("/params/uri")
                    .and_then(serde_json::Value::as_str)
                    == Some(uri)
            }) {
                return Ok(Some(self.diagnostics.remove(position)));
            }
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Ok(None);
            }
            let message = match self.messages.recv_timeout(remaining) {
                Ok(message) => message,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => return Ok(None),
                Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => {
                    return Err(LspError::Io("server output closed".into()));
                }
            };
            if message.get("method").and_then(serde_json::Value::as_str)
                == Some("textDocument/publishDiagnostics")
            {
                self.diagnostics.push(message);
            }
        }
    }

    pub fn document_diagnostics(
        &mut self,
        uri: &str,
    ) -> Result<Option<serde_json::Value>, LspError> {
        if self.server_capabilities.get("diagnosticProvider").is_none() {
            return Ok(None);
        }
        self.request(
            "textDocument/diagnostic",
            serde_json::json!({
                "textDocument": {"uri": uri},
                "previousResultId": null
            }),
        )
        .map(Some)
    }

    fn notify(&mut self, method: &str, params: serde_json::Value) -> Result<(), LspError> {
        send_lsp_message(
            &mut self.stdin,
            &serde_json::json!({"jsonrpc":"2.0","method":method,"params":params}),
        )
    }

    fn request(
        &mut self,
        method: &str,
        params: serde_json::Value,
    ) -> Result<serde_json::Value, LspError> {
        use std::time::Duration;
        self.next_id += 1;
        let id = self.next_id;
        send_lsp_message(
            &mut self.stdin,
            &serde_json::json!({"jsonrpc":"2.0","id":id,"method":method,"params":params}),
        )?;
        loop {
            let message = self
                .messages
                .recv_timeout(Duration::from_secs(60))
                .map_err(|error| match error {
                    std::sync::mpsc::RecvTimeoutError::Timeout => LspError::Timeout,
                    std::sync::mpsc::RecvTimeoutError::Disconnected => {
                        LspError::Io("server output closed".into())
                    }
                })?;
            if message.get("method").and_then(serde_json::Value::as_str)
                == Some("textDocument/publishDiagnostics")
            {
                self.diagnostics.push(message);
                continue;
            }
            if message.get("id").and_then(serde_json::Value::as_u64) == Some(id) {
                if let Some(error) = message.get("error") {
                    return Err(LspError::Server(error.to_string()));
                }
                return Ok(message
                    .get("result")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null));
            }
        }
    }

    pub fn shutdown(&mut self) -> Result<(), LspError> {
        if self.stopped {
            return Ok(());
        }
        self.request("shutdown", serde_json::Value::Null)?;
        self.notify("exit", serde_json::Value::Null)?;
        self.child
            .wait()
            .map_err(|error| LspError::Io(error.to_string()))?;
        self.stopped = true;
        Ok(())
    }
}

impl Drop for LspClient {
    fn drop(&mut self) {
        if !self.stopped {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }
}

fn send_lsp_message(writer: &mut impl Write, value: &serde_json::Value) -> Result<(), LspError> {
    let bytes = serde_json::to_vec(value).map_err(|error| LspError::Protocol(error.to_string()))?;
    write!(writer, "Content-Length: {}\r\n\r\n", bytes.len())
        .and_then(|_| writer.write_all(&bytes))
        .and_then(|_| writer.flush())
        .map_err(|error| LspError::Io(error.to_string()))
}

fn read_lsp_messages(reader: impl Read, sender: std::sync::mpsc::Sender<serde_json::Value>) {
    use std::io::BufRead;
    let mut reader = std::io::BufReader::new(reader);
    loop {
        let mut length = None;
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                return;
            }
            if line == "\r\n" || line == "\n" {
                break;
            }
            if let Some(value) = line.strip_prefix("Content-Length:") {
                length = value.trim().parse::<usize>().ok();
            }
        }
        let Some(length) = length.filter(|length| *length <= 16 * 1024 * 1024) else {
            return;
        };
        let mut body = vec![0u8; length];
        if reader.read_exact(&mut body).is_err() {
            return;
        }
        let Ok(value) = serde_json::from_slice(&body) else {
            return;
        };
        if sender.send(value).is_err() {
            return;
        }
    }
}

fn file_uri(path: &Path) -> Result<String, LspError> {
    let absolute = std::fs::canonicalize(path).map_err(|error| LspError::Io(error.to_string()))?;
    #[cfg(windows)]
    let uri = {
        let path = absolute.to_string_lossy();
        let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
        format!("file:///{}", encode_file_uri_path(&path.replace('\\', "/")))
    };
    #[cfg(not(windows))]
    let uri = format!(
        "file://{}",
        encode_file_uri_path(&absolute.to_string_lossy())
    );
    Ok(uri)
}

fn encode_file_uri_path(path: &str) -> String {
    let mut encoded = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~:".contains(&byte) {
            encoded.push(char::from(byte));
        } else {
            use std::fmt::Write as _;
            let _ = write!(encoded, "%{byte:02X}");
        }
    }
    encoded
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temp_dir() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "specweave-editor-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn editor_search_replace_line_navigation_and_save_round_trip() {
        let root = temp_dir();
        let path = root.join("sample.rs");
        fs::write(
            &path,
            [
                0xEF, 0xBB, 0xBF, b'f', b'n', b' ', b'o', b'l', b'd', b'\r', b'\n',
            ],
        )
        .unwrap();
        let mut document =
            EditorDocument::open(path.clone(), PathBuf::from("sample.rs"), 1024).unwrap();
        assert_eq!(document.find("old", 0), Some(3));
        assert_eq!(document.offset_of_line(1), Ok(0));
        assert_eq!(document.replace_all("old", "new"), 1);
        assert!(document.is_dirty());
        document.save().unwrap();
        assert!(!document.is_dirty());
        assert_eq!(
            fs::read(path).unwrap(),
            [
                0xEF, 0xBB, 0xBF, b'f', b'n', b' ', b'n', b'e', b'w', b'\r', b'\n'
            ]
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn line_endings_open_without_silent_rewrite_and_require_opt_in_conversion_when_mixed() {
        let root = temp_dir();
        for (name, bytes, expected) in [
            ("lf.rs", b"one\ntwo\n".as_slice(), "LF"),
            ("crlf.toml", b"one\r\ntwo\r\n".as_slice(), "CRLF"),
            (
                "mixed.md",
                b"one\r\ntwo\nthree\r".as_slice(),
                "Mixed (read-only)",
            ),
            ("bom.rs", b"\xEF\xBB\xBFfn main() {}\r\n".as_slice(), "CRLF"),
            ("empty.txt", b"".as_slice(), "None"),
            ("no-final-newline.md", b"last line".as_slice(), "None"),
        ] {
            let path = root.join(name);
            fs::write(&path, bytes).unwrap();
            let mut document =
                EditorDocument::open(path.clone(), PathBuf::from(name), 1024).unwrap();
            assert_eq!(document.line_ending_description(), expected, "{name}");
            if name == "mixed.md" {
                assert!(document.is_read_only());
                assert_eq!(document.text, "one\ntwo\nthree\n");
                document.save().unwrap();
                assert_eq!(fs::read(&path).unwrap(), bytes);
                assert!(document.convert_mixed_line_endings(LineEnding::CrLf));
                assert!(!document.is_read_only());
                document.save().unwrap();
                assert_eq!(fs::read(path).unwrap(), b"one\r\ntwo\r\nthree\r\n");
            } else {
                assert!(!document.is_read_only());
                assert_eq!(fs::read(&path).unwrap(), bytes);
                if name == "lf.rs" {
                    document.text = document.text.replace("one", "ONE");
                    document.save().unwrap();
                    assert_eq!(fs::read(&path).unwrap(), b"ONE\ntwo\n");
                } else if name == "empty.txt" {
                    document.text.push_str("created");
                    document.save().unwrap();
                    assert_eq!(fs::read(&path).unwrap(), b"created");
                } else if name == "no-final-newline.md" {
                    document.text.push_str(" edited");
                    document.save().unwrap();
                    assert_eq!(fs::read(&path).unwrap(), b"last line edited");
                }
            }
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn refuses_external_edits_and_binary_or_oversized_files() {
        let root = temp_dir();
        let path = root.join("sample.txt");
        fs::write(&path, "original").unwrap();
        let mut document =
            EditorDocument::open(path.clone(), PathBuf::from("sample.txt"), 10).unwrap();
        document.text.push('!');
        fs::write(&path, "external").unwrap();
        assert_eq!(document.save(), Err(EditorError::ExternalModification));
        fs::write(root.join("bin"), [0, 1, 2]).unwrap();
        assert_eq!(
            EditorDocument::open(root.join("bin"), PathBuf::from("bin"), 10).unwrap_err(),
            EditorError::BinaryContent
        );
        fs::write(root.join("big"), "0123456789ABCDEF").unwrap();
        assert!(matches!(
            EditorDocument::open(root.join("big"), PathBuf::from("big"), 10),
            Err(EditorError::TooLarge { .. })
        ));
        fs::write(root.join("program.exe"), "plain utf8 but unsupported").unwrap();
        assert_eq!(
            EditorDocument::open(root.join("program.exe"), PathBuf::from("program.exe"), 1024)
                .unwrap_err(),
            EditorError::UnsupportedFormat
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn workspace_listing_is_lazy_and_does_not_follow_links() {
        let root = temp_dir();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/main.rs"), "fn main() {}\n").unwrap();
        fs::create_dir(root.join("target")).unwrap();
        fs::write(root.join("target/out"), "generated").unwrap();
        fs::write(root.join("program.exe"), "binary placeholder").unwrap();
        let explorer = WorkspaceExplorer::new(&root, ["target".to_owned()]).unwrap();
        let entries = explorer.list(Path::new("")).unwrap();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "src");
        assert_eq!(explorer.list(Path::new("src")).unwrap().len(), 1);
        assert_eq!(
            explorer.list(Path::new("../")).unwrap_err(),
            EditorError::OutsideWorkspace
        );
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(std::env::temp_dir(), root.join("external")).unwrap();
            assert!(
                !explorer
                    .list(Path::new(""))
                    .unwrap()
                    .iter()
                    .any(|entry| entry.name == "external")
            );
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn explicitly_opened_git_ignored_log_and_extensionless_file_remain_readable() {
        let root = temp_dir();
        fs::write(root.join(".gitignore"), "ignored.log\n").unwrap();
        fs::write(root.join("ignored.log"), "log data\n").unwrap();
        fs::write(root.join("READMELESS"), "plain UTF-8\n").unwrap();
        let explorer = WorkspaceExplorer::new(&root, [".git".into()]).unwrap();
        assert_eq!(
            explorer
                .open_file(Path::new("ignored.log"), 1024)
                .unwrap()
                .text,
            "log data\n"
        );
        assert_eq!(
            explorer
                .open_file(Path::new("READMELESS"), 1024)
                .unwrap()
                .text,
            "plain UTF-8\n"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    #[ignore = "requires a real rust-analyzer binary; the baseline PATH resolves only a rustup shim"]
    fn rust_analyzer_lsp_initialize_diagnostics_hover_and_definition_when_configured() {
        let Ok(server) = std::env::var("SPECWEAVE_TEST_RUST_ANALYZER") else {
            return;
        };
        let root = temp_dir();
        fs::create_dir_all(root.join("src")).unwrap();
        fs::write(
            root.join("Cargo.toml"),
            "[package]\nname='lsp-fixture'\nversion='0.1.0'\nedition='2024'\n",
        )
        .unwrap();
        let source = "pub fn target() {}\npub fn caller() { target(); }\n";
        let file = root.join("src/lib.rs");
        fs::write(&file, source).unwrap();
        let mut client = LspClient::start(server, &root).unwrap();
        client.open_document(&file, "rust", 1, source).unwrap();
        let uri = file_uri(&file).unwrap();
        let diagnostics = client
            .wait_for_diagnostics(&uri, std::time::Duration::from_secs(2))
            .unwrap()
            .or(client.document_diagnostics(&uri).unwrap());
        assert!(
            diagnostics.is_some(),
            "server should publish diagnostics for an opened Rust document"
        );
        let hover = client.hover(&uri, 1, 18).unwrap();
        assert!(
            !hover.is_null(),
            "hover should resolve the target symbol: {hover}"
        );
        let definition = client.definition(&uri, 1, 18).unwrap();
        assert!(!definition.is_null(), "definition should return a location");
        assert!(definition.to_string().contains("lib.rs"));
        client.shutdown().unwrap();
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn lsp_content_length_framing_round_trips_synthetic_messages() {
        let expected =
            serde_json::json!({"jsonrpc":"2.0","id":7,"method":"shutdown","params":null});
        let mut bytes = Vec::new();
        send_lsp_message(&mut bytes, &expected).unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        read_lsp_messages(std::io::Cursor::new(bytes), sender);
        assert_eq!(receiver.recv().unwrap(), expected);
    }
}
