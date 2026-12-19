use crate::{ShellProfile, TerminalSize, screen::terminal_snapshot};
use portable_pty::{Child, CommandBuilder, ExitStatus, PtySize, native_pty_system};
use std::{
    collections::BTreeMap,
    env,
    io::{Read, Write},
    num::NonZeroU16,
    path::Path,
    sync::{
        Arc, RwLock,
        mpsc::{self, Receiver, RecvTimeoutError, Sender, SyncSender, TryRecvError},
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use vt100::Parser;

const MAX_COLUMNS: u16 = 500;
const MAX_ROWS: u16 = 200;
const MAX_SCROLLBACK_ROWS: usize = 50_000;
const READ_CHUNK_BYTES: usize = 8192;
const PWSH_READY_MARKER: &[u8] = b"\x1b]777;SPECWEAVE-PS7-READY\x07";
const PWSH_STARTUP_CHECK: &str = "if ($PSVersionTable.PSVersion.Major -lt 7) { [Console]::Error.WriteLine('SpecWeave requires PowerShell 7; detected ' + $PSVersionTable.PSVersion); exit 70 }; [Console]::Write([char]27 + ']777;SPECWEAVE-PS7-READY' + [char]7)";

pub type TerminalSessionId = u64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TerminalEvent {
    Started,
    Exited {
        exit_code: u32,
        success: bool,
        signal: Option<String>,
    },
    Error(String),
    Closed,
}

enum SessionCommand {
    Input(Vec<u8>),
    Interrupt,
    Resize(TerminalSize),
    Scrollback(usize),
    Close,
}

enum ReaderMessage {
    Bytes(Vec<u8>),
    End,
    Error(String),
}

struct SessionHandle {
    commands: Sender<SessionCommand>,
    snapshot: Arc<RwLock<crate::TerminalSnapshot>>,
    events: Receiver<TerminalEvent>,
    worker: Option<JoinHandle<()>>,
}

impl Drop for SessionHandle {
    fn drop(&mut self) {
        let _ = self.commands.send(SessionCommand::Close);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

pub struct TerminalManager {
    sessions: BTreeMap<TerminalSessionId, SessionHandle>,
    next_id: TerminalSessionId,
    max_scrollback_rows: usize,
}

impl Default for TerminalManager {
    fn default() -> Self {
        Self::new(5000)
    }
}

impl TerminalManager {
    pub fn new(max_scrollback_rows: usize) -> Self {
        Self {
            sessions: BTreeMap::new(),
            next_id: 1,
            max_scrollback_rows: max_scrollback_rows.min(MAX_SCROLLBACK_ROWS),
        }
    }

    pub fn start_session(
        &mut self,
        shell: &ShellProfile,
        workspace_root: &Path,
        current_directory: Option<&Path>,
        size: TerminalSize,
    ) -> Result<TerminalSessionId, String> {
        let workspace_root = workspace_root
            .canonicalize()
            .map_err(|error| format!("Workspace root is unavailable: {error}"))?;
        if !workspace_root.is_dir() {
            return Err("Workspace root must be a directory".into());
        }
        let current_directory = current_directory.unwrap_or(&workspace_root);
        let current_directory = current_directory
            .canonicalize()
            .map_err(|error| format!("Terminal working directory is unavailable: {error}"))?;
        if !current_directory.starts_with(&workspace_root) || !current_directory.is_dir() {
            return Err("Terminal working directory must remain inside the workspace".into());
        }
        if size.columns == 0 || size.rows == 0 {
            return Err("Terminal dimensions must be non-zero".into());
        }
        let executable = crate::resolve_shell_executable(&shell.executable)?;
        if !executable.is_file() {
            return Err("Shell executable must be a file".into());
        }

        let size = TerminalSize {
            columns: size.columns.clamp(1, MAX_COLUMNS),
            rows: size.rows.clamp(1, MAX_ROWS),
            pixel_width: size.pixel_width,
            pixel_height: size.pixel_height,
        };
        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows: size.rows,
                cols: size.columns,
                pixel_width: size.pixel_width,
                pixel_height: size.pixel_height,
            })
            .map_err(|error| format!("Could not open native PTY: {error}"))?;
        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|error| format!("Could not read from PTY: {error}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|error| format!("Could not write to PTY: {error}"))?;
        let mut command = CommandBuilder::new(executable.as_os_str());
        command.args(&shell.arguments);
        let startup_marker = if is_powershell7_executable(&executable) {
            command.arg("-NoExit");
            command.arg("-Command");
            command.arg(PWSH_STARTUP_CHECK);
            Some(PWSH_READY_MARKER.to_vec())
        } else {
            None
        };
        #[cfg(windows)]
        if executable
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.eq_ignore_ascii_case("pwsh.exe"))
        {
            let path = path_with_executable_directory(env::var_os("PATH"), &executable)
                .ok_or_else(|| "Could not preserve PATH for the PowerShell 7 process".to_owned())?;
            command.env("PATH", path);
        }
        let command_directory = shell_compatible_path(&current_directory);
        command.cwd(command_directory.as_os_str());
        #[cfg(not(windows))]
        {
            command.env("TERM", "xterm-256color");
            command.env("COLORTERM", "truecolor");
        }
        let mut child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| format!("Could not start shell in PTY: {error}"))?;
        drop(pair.slave);

        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1).max(1);
        let (command_tx, command_rx) = mpsc::channel();
        let (reader_tx, reader_rx) = mpsc::sync_channel(16);
        let (event_tx, event_rx) = mpsc::channel();
        let parser = Parser::new(
            NonZeroU16::new(size.rows).expect("terminal row count was clamped above zero"),
            NonZeroU16::new(size.columns).expect("terminal column count was clamped above zero"),
            self.max_scrollback_rows,
        );
        let snapshot = Arc::new(RwLock::new(terminal_snapshot(&parser, 0)));
        let worker_snapshot = Arc::clone(&snapshot);
        let reader_thread = thread::Builder::new()
            .name(format!("specweave-pty-reader-{id}"))
            .spawn(move || read_pty(reader, reader_tx))
            .map_err(|error| {
                let _ = child.kill();
                let _ = child.wait();
                format!("Could not start PTY reader: {error}")
            })?;
        let mut start_failure_killer = child.clone_killer();
        let worker = thread::Builder::new()
            .name(format!("specweave-pty-{id}"))
            .spawn(move || {
                SessionWorker {
                    child,
                    master: pair.master,
                    writer,
                    commands: command_rx,
                    reader: reader_rx,
                    events: event_tx,
                    snapshot: worker_snapshot,
                    parser,
                    reader_thread,
                    startup_marker,
                }
                .run();
            })
            .map_err(|error| {
                let _ = start_failure_killer.kill();
                format!("Could not start PTY worker: {error}")
            })?;
        self.sessions.insert(
            id,
            SessionHandle {
                commands: command_tx,
                snapshot,
                events: event_rx,
                worker: Some(worker),
            },
        );
        Ok(id)
    }

    pub fn session_ids(&self) -> Vec<TerminalSessionId> {
        self.sessions.keys().copied().collect()
    }

    pub fn set_max_scrollback_rows(&mut self, rows: usize) {
        self.max_scrollback_rows = rows.min(MAX_SCROLLBACK_ROWS);
    }

    pub fn snapshot(&self, id: TerminalSessionId) -> Option<crate::TerminalSnapshot> {
        self.sessions.get(&id).map(|session| {
            session
                .snapshot
                .read()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .clone()
        })
    }

    pub fn send_input(&self, id: TerminalSessionId, bytes: Vec<u8>) -> Result<(), String> {
        self.session(id)?
            .commands
            .send(SessionCommand::Input(bytes))
            .map_err(|_| closed_session_error(id))
    }

    pub fn send_interrupt(&self, id: TerminalSessionId) -> Result<(), String> {
        self.session(id)?
            .commands
            .send(SessionCommand::Interrupt)
            .map_err(|_| closed_session_error(id))
    }

    pub fn resize(&self, id: TerminalSessionId, size: TerminalSize) -> Result<(), String> {
        if size.columns == 0 || size.rows == 0 {
            return Err("Terminal dimensions must be non-zero".into());
        }
        self.session(id)?
            .commands
            .send(SessionCommand::Resize(TerminalSize {
                columns: size.columns.clamp(1, MAX_COLUMNS),
                rows: size.rows.clamp(1, MAX_ROWS),
                pixel_width: size.pixel_width,
                pixel_height: size.pixel_height,
            }))
            .map_err(|_| closed_session_error(id))
    }

    pub fn set_scrollback(&self, id: TerminalSessionId, offset: usize) -> Result<(), String> {
        self.session(id)?
            .commands
            .send(SessionCommand::Scrollback(
                offset.min(self.max_scrollback_rows),
            ))
            .map_err(|_| closed_session_error(id))
    }

    pub fn try_event(&self, id: TerminalSessionId) -> Result<TerminalEvent, TryRecvError> {
        self.sessions
            .get(&id)
            .ok_or(TryRecvError::Disconnected)?
            .events
            .try_recv()
    }

    pub fn close_session(&mut self, id: TerminalSessionId) -> bool {
        self.sessions.remove(&id).is_some()
    }

    fn session(&self, id: TerminalSessionId) -> Result<&SessionHandle, String> {
        self.sessions
            .get(&id)
            .ok_or_else(|| format!("Terminal session {id} is not active"))
    }
}

fn closed_session_error(id: TerminalSessionId) -> String {
    format!("Terminal session {id} is no longer running; start a new session.")
}

impl Drop for TerminalManager {
    fn drop(&mut self) {
        self.sessions.clear();
    }
}

#[cfg(windows)]
fn shell_compatible_path(path: &Path) -> std::path::PathBuf {
    let Some(value) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(unc) = value.strip_prefix(r"\\?\UNC\") {
        std::path::PathBuf::from(format!(r"\{unc}"))
    } else if let Some(local) = value.strip_prefix(r"\\?\") {
        std::path::PathBuf::from(local)
    } else {
        path.to_path_buf()
    }
}

#[cfg(not(windows))]
fn shell_compatible_path(path: &Path) -> std::path::PathBuf {
    path.to_path_buf()
}

fn read_pty(mut reader: Box<dyn Read + Send>, sender: SyncSender<ReaderMessage>) {
    let mut buffer = vec![0_u8; READ_CHUNK_BYTES];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) => {
                let _ = sender.send(ReaderMessage::End);
                break;
            }
            Ok(read) => {
                if sender
                    .send(ReaderMessage::Bytes(buffer[..read].to_vec()))
                    .is_err()
                {
                    break;
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => {
                let _ = sender.send(ReaderMessage::Error(error.to_string()));
                break;
            }
        }
    }
}

struct SessionWorker {
    child: Box<dyn Child + Send + Sync>,
    master: Box<dyn portable_pty::MasterPty + Send>,
    writer: Box<dyn Write + Send>,
    commands: Receiver<SessionCommand>,
    reader: Receiver<ReaderMessage>,
    events: Sender<TerminalEvent>,
    snapshot: Arc<RwLock<crate::TerminalSnapshot>>,
    parser: Parser,
    reader_thread: JoinHandle<()>,
    startup_marker: Option<Vec<u8>>,
}

impl SessionWorker {
    fn run(self) {
        let Self {
            mut child,
            master,
            mut writer,
            commands,
            reader,
            events,
            snapshot,
            mut parser,
            reader_thread,
            mut startup_marker,
        } = self;
        let mut scrollback_offset = 0;
        let mut exit_status: Option<ExitStatus> = None;
        let mut reader_finished = false;
        let mut closing = false;
        let mut started = false;
        let start_time = std::time::Instant::now();
        let startup_deadline = startup_marker
            .as_ref()
            .map(|_| start_time + Duration::from_secs(10));
        let mut startup_matcher = StartupMarkerMatcher::default();
        let mut last_error = None;
        let mut exit_observed_at = None;
        while !closing {
            loop {
                match commands.try_recv() {
                    Ok(SessionCommand::Input(bytes)) => {
                        if let Err(error) = writer.write_all(&bytes).and_then(|()| writer.flush()) {
                            last_error = Some(format!("PTY input failed: {error}"));
                            closing = true;
                        }
                    }
                    Ok(SessionCommand::Interrupt) => {
                        let result = writer
                            .write_all(&[3])
                            .and_then(|()| writer.flush())
                            .map_err(|error| error.to_string());
                        if let Err(error) = result {
                            let message = format!("PTY interrupt failed: {error}");
                            let _ = events.send(TerminalEvent::Error(message.clone()));
                            last_error = Some(message);
                        }
                    }
                    Ok(SessionCommand::Resize(size)) => {
                        if let Err(error) = master.resize(PtySize {
                            rows: size.rows,
                            cols: size.columns,
                            pixel_width: size.pixel_width,
                            pixel_height: size.pixel_height,
                        }) {
                            last_error = Some(format!("PTY resize failed: {error}"));
                        } else {
                            parser.screen_mut().set_size(
                                NonZeroU16::new(size.rows).unwrap_or(NonZeroU16::MIN),
                                NonZeroU16::new(size.columns).unwrap_or(NonZeroU16::MIN),
                            );
                            publish_snapshot(&parser, scrollback_offset, &snapshot);
                        }
                    }
                    Ok(SessionCommand::Scrollback(offset)) => {
                        scrollback_offset = offset.min(parser.screen().scrollback_len());
                        parser.screen_mut().set_scrollback(scrollback_offset);
                        publish_snapshot(&parser, scrollback_offset, &snapshot);
                    }
                    Ok(SessionCommand::Close) => closing = true,
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => {
                        closing = true;
                        break;
                    }
                }
            }
            if closing {
                break;
            }
            match reader.recv_timeout(Duration::from_millis(12)) {
                Ok(ReaderMessage::Bytes(bytes)) => {
                    if let Some(marker) = startup_marker.as_ref()
                        && startup_matcher.feed(&bytes, marker)
                    {
                        startup_marker = None;
                        started = true;
                        let _ = events.send(TerminalEvent::Started);
                    }
                    parser.process(&bytes);
                    for response in terminal_query_responses(&bytes, &parser) {
                        if let Err(error) =
                            writer.write_all(&response).and_then(|()| writer.flush())
                        {
                            last_error = Some(format!("PTY terminal response failed: {error}"));
                            closing = true;
                            break;
                        }
                    }
                    if scrollback_offset == 0 {
                        publish_snapshot(&parser, 0, &snapshot);
                    } else {
                        scrollback_offset = parser.screen().scrollback_len().min(scrollback_offset);
                        parser.screen_mut().set_scrollback(scrollback_offset);
                        publish_snapshot(&parser, scrollback_offset, &snapshot);
                    }
                }
                Ok(ReaderMessage::End) => reader_finished = true,
                Ok(ReaderMessage::Error(error)) => {
                    last_error = Some(format!("PTY output failed: {error}"));
                    reader_finished = true;
                }
                Err(RecvTimeoutError::Disconnected) => reader_finished = true,
                Err(RecvTimeoutError::Timeout) => {}
            }
            if exit_status.is_none() {
                match child.try_wait() {
                    Ok(status) => {
                        exit_status = status;
                        if exit_status.is_some() {
                            exit_observed_at = Some(std::time::Instant::now());
                        } else if startup_marker.is_none()
                            && !started
                            && start_time.elapsed() >= Duration::from_millis(200)
                        {
                            let _ = events.send(TerminalEvent::Started);
                            started = true;
                        }
                    }
                    Err(error) => {
                        last_error = Some(format!("PTY child status failed: {error}"));
                        closing = true;
                    }
                }
            }
            if reader_finished && exit_status.is_none() {
                let _ = child.kill();
                exit_status = child.wait().ok();
            }
            if startup_deadline.is_some_and(|deadline| std::time::Instant::now() >= deadline)
                && !started
                && exit_status.is_none()
            {
                last_error = Some(
                    "PowerShell 7 startup/version check timed out before the PTY became ready"
                        .into(),
                );
                closing = true;
            }
            if exit_status.is_some() && reader_finished {
                break;
            }
            if exit_observed_at.is_some_and(|at| at.elapsed() >= Duration::from_millis(100)) {
                break;
            }
        }
        if exit_status.is_none() {
            let _ = child.kill();
            exit_status = child.wait().ok();
        }
        drop(writer);
        drop(reader);
        drop(master);
        let _ = reader_thread.join();
        if let Some(error) = last_error {
            let _ = events.send(TerminalEvent::Error(error));
        }
        if let Some(status) = exit_status {
            let _ = events.send(TerminalEvent::Exited {
                exit_code: status.exit_code(),
                success: status.success(),
                signal: status.signal().map(str::to_owned),
            });
        }
        let _ = events.send(TerminalEvent::Closed);
    }
}

fn terminal_query_responses(bytes: &[u8], parser: &Parser) -> Vec<Vec<u8>> {
    let mut responses = Vec::new();
    for query in bytes.windows(4) {
        match query {
            b"\x1b[6n" => {
                let (row, column) = parser.screen().cursor_position();
                responses.push(format!("\x1b[{};{}R", row + 1, column + 1).into_bytes());
            }
            b"\x1b[5n" => responses.push(b"\x1b[0n".to_vec()),
            _ => {}
        }
    }
    for query in bytes.windows(3) {
        if query == b"\x1b[c" {
            responses.push(b"\x1b[?1;2c".to_vec());
        }
    }
    responses
}

fn path_with_executable_directory(
    current_path: Option<std::ffi::OsString>,
    executable: &Path,
) -> Option<std::ffi::OsString> {
    let executable_directory = executable.parent()?;
    let mut entries = vec![executable_directory.to_path_buf()];
    if let Some(current_path) = current_path {
        entries.extend(env::split_paths(&current_path));
    }
    env::join_paths(entries).ok()
}

fn is_powershell7_executable(executable: &Path) -> bool {
    executable
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| {
            name.eq_ignore_ascii_case("pwsh.exe") || name.eq_ignore_ascii_case("pwsh")
        })
}

#[derive(Default)]
struct StartupMarkerMatcher {
    pending: Vec<u8>,
}

impl StartupMarkerMatcher {
    fn feed(&mut self, bytes: &[u8], marker: &[u8]) -> bool {
        self.pending.extend_from_slice(bytes);
        if self
            .pending
            .windows(marker.len())
            .any(|window| window == marker)
        {
            return true;
        }
        let retained = marker.len().saturating_sub(1);
        if self.pending.len() > retained {
            self.pending.drain(..self.pending.len() - retained);
        }
        false
    }
}

fn publish_snapshot(
    parser: &Parser,
    scrollback_offset: usize,
    snapshot: &RwLock<crate::TerminalSnapshot>,
) {
    *snapshot
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner) =
        terminal_snapshot(parser, scrollback_offset);
}
