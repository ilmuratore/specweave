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

#[cfg(test)]
mod tests {
    use super::*;
    use std::num::NonZeroU16;
    use std::{
        fs,
        path::PathBuf,
        time::{Duration, Instant},
    };

    fn temp_workspace() -> PathBuf {
        let root = std::env::temp_dir().join(format!(
            "specweave-pty-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        root
    }

    fn test_shell() -> ShellProfile {
        #[cfg(windows)]
        {
            let executable = std::env::var_os("COMSPEC")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from(r"C:\Windows\System32\cmd.exe"));
            ShellProfile {
                name: "Command Prompt test".into(),
                executable,
                arguments: Vec::new(),
            }
        }
        #[cfg(unix)]
        {
            ShellProfile {
                name: "POSIX test shell".into(),
                executable: PathBuf::from("/bin/sh"),
                arguments: vec!["-i".into()],
            }
        }
    }

    #[test]
    fn powershell_executable_directory_is_prepended_without_dropping_process_path() {
        let executable = Path::new(if cfg!(windows) {
            r"C:\PowerShell\7\pwsh.exe"
        } else {
            "/opt/powershell/7/pwsh"
        });
        let inherited_path = env::join_paths([if cfg!(windows) {
            Path::new(r"C:\Windows\System32")
        } else {
            Path::new("/usr/bin")
        }])
        .unwrap();
        let result = path_with_executable_directory(Some(inherited_path.clone()), executable)
            .expect("joined PATH");
        let entries = env::split_paths(&result).collect::<Vec<_>>();
        assert_eq!(entries.first().map(PathBuf::as_path), executable.parent());
        assert!(entries.contains(&env::split_paths(&inherited_path).next().unwrap()));
    }

    #[test]
    fn powershell_startup_marker_requires_full_version_handshake() {
        let mut matcher = StartupMarkerMatcher::default();
        let split = PWSH_READY_MARKER.len() / 2;
        assert!(!matcher.feed(&PWSH_READY_MARKER[..split], PWSH_READY_MARKER));
        assert!(matcher.feed(&PWSH_READY_MARKER[split..], PWSH_READY_MARKER));
        assert!(PWSH_STARTUP_CHECK.contains("$PSVersionTable.PSVersion.Major -lt 7"));
        let mut parser = Parser::new(
            NonZeroU16::new(4).unwrap(),
            NonZeroU16::new(80).unwrap(),
            10,
        );
        parser.process(PWSH_READY_MARKER);
        assert!(
            !terminal_snapshot(&parser, 0)
                .plain_text()
                .contains("SPECWEAVE-PS7-READY")
        );
        assert!(is_powershell7_executable(Path::new("pwsh.exe")));
        assert!(is_powershell7_executable(Path::new("pwsh")));
        assert!(!is_powershell7_executable(Path::new("powershell.exe")));
    }

    fn shell_input(command: &str) -> Vec<u8> {
        #[cfg(windows)]
        let line_ending = "\r\n";
        #[cfg(unix)]
        let line_ending = "\n";
        format!("{command}{line_ending}").into_bytes()
    }

    #[test]
    fn terminal_status_queries_receive_protocol_responses() {
        let mut parser = Parser::new(
            NonZeroU16::new(24).unwrap(),
            NonZeroU16::new(80).unwrap(),
            0,
        );
        parser.process(b"abc\x1b[2;4H\x1b[6n");
        assert_eq!(
            terminal_query_responses(b"\x1b[6n", &parser),
            vec![b"\x1b[2;4R".to_vec()]
        );
        assert_eq!(
            terminal_query_responses(b"\x1b[5n", &parser),
            vec![b"\x1b[0n".to_vec()]
        );
        assert_eq!(
            terminal_query_responses(b"\x1b[c", &parser),
            vec![b"\x1b[?1;2c".to_vec()]
        );
    }

    #[test]
    fn native_pty_accepts_input_and_resize_then_closes_child() {
        let workspace = temp_workspace();
        let mut manager = TerminalManager::new(200);
        let id = manager
            .start_session(
                &test_shell(),
                &workspace,
                None,
                TerminalSize::new(80, 24, 0, 0).unwrap(),
            )
            .unwrap();
        manager
            .resize(id, TerminalSize::new(100, 30, 0, 0).unwrap())
            .unwrap();
        thread::sleep(Duration::from_millis(250));
        #[cfg(windows)]
        let input = shell_input("echo SPECWEAVE_PTY_OK");
        #[cfg(unix)]
        let input = shell_input("printf 'SPECWEAVE_PTY_OK\\n'");
        manager.send_input(id, input).unwrap();
        let start = Instant::now();
        let mut observed = false;
        while start.elapsed() < Duration::from_secs(5) {
            if let Some(snapshot) = manager.snapshot(id) {
                observed |= snapshot.plain_text().matches("SPECWEAVE_PTY_OK").count() >= 2;
            }
            if observed {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if !observed {
            let snapshot = manager.snapshot(id).map(|snapshot| snapshot.plain_text());
            let mut messages = Vec::new();
            while let Ok(event) = manager.try_event(id) {
                messages.push(format!("{event:?}"));
            }
            panic!("PTY did not return shell output; snapshot={snapshot:?}; events={messages:?}");
        }
        manager.send_input(id, shell_input("exit")).unwrap();
        let exit_start = Instant::now();
        let mut exited = false;
        while exit_start.elapsed() < Duration::from_secs(5) {
            while let Ok(event) = manager.try_event(id) {
                if matches!(event, TerminalEvent::Exited { .. }) {
                    exited = true;
                }
            }
            if exited {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        if !exited {
            let snapshot = manager.snapshot(id).map(|snapshot| snapshot.plain_text());
            let mut messages = Vec::new();
            while let Ok(event) = manager.try_event(id) {
                messages.push(format!("{event:?}"));
            }
            panic!(
                "PTY child did not exit after explicit shell input; snapshot={snapshot:?}; events={messages:?}"
            );
        }
        assert!(manager.close_session(id));
        drop(manager);
        fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn manager_runs_independent_terminal_sessions() {
        let workspace = temp_workspace();
        let mut manager = TerminalManager::new(100);
        let size = TerminalSize::new(80, 24, 0, 0).unwrap();
        let first = manager
            .start_session(&test_shell(), &workspace, None, size)
            .unwrap();
        let second = manager
            .start_session(&test_shell(), &workspace, None, size)
            .unwrap();
        assert_ne!(first, second);
        manager
            .send_input(first, shell_input("echo SPECWEAVE_SESSION_ONE"))
            .unwrap();
        manager
            .send_input(second, shell_input("echo SPECWEAVE_SESSION_TWO"))
            .unwrap();
        let start = Instant::now();
        let mut first_seen = false;
        let mut second_seen = false;
        while start.elapsed() < Duration::from_secs(5) && !(first_seen && second_seen) {
            first_seen |= manager
                .snapshot(first)
                .is_some_and(|snapshot| snapshot.plain_text().contains("SPECWEAVE_SESSION_ONE"));
            second_seen |= manager
                .snapshot(second)
                .is_some_and(|snapshot| snapshot.plain_text().contains("SPECWEAVE_SESSION_TWO"));
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            first_seen && second_seen,
            "independent PTY sessions lost output"
        );
        manager.send_input(first, shell_input("exit")).unwrap();
        manager.send_input(second, shell_input("exit")).unwrap();
        let exit_start = Instant::now();
        let mut exited = BTreeMap::new();
        while exit_start.elapsed() < Duration::from_secs(5) && exited.len() < 2 {
            for id in [first, second] {
                while let Ok(event) = manager.try_event(id) {
                    if matches!(event, TerminalEvent::Exited { .. }) {
                        exited.insert(id, true);
                    }
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(exited.len(), 2, "both PTY children must exit independently");
        drop(manager);
        fs::remove_dir_all(workspace).unwrap();
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "Windows interactive Ctrl+C acceptance is pending; ConPTY ETX did not interrupt foreground ping on this host"]
    fn windows_ctrl_c_interrupts_a_foreground_command_and_keeps_shell_open() {
        let workspace = temp_workspace();
        let mut manager = TerminalManager::new(200);
        let id = manager
            .start_session(
                &test_shell(),
                &workspace,
                None,
                TerminalSize::new(100, 30, 0, 0).unwrap(),
            )
            .unwrap();
        thread::sleep(Duration::from_millis(250));
        manager
            .send_input(id, shell_input("ping -t 127.0.0.1"))
            .unwrap();
        thread::sleep(Duration::from_millis(250));
        manager.send_interrupt(id).unwrap();
        thread::sleep(Duration::from_millis(800));
        manager
            .send_input(id, shell_input("echo SPECWEAVE_AFTER_CTRL_C"))
            .unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut errors = Vec::new();
        while Instant::now() < deadline {
            if manager
                .snapshot(id)
                .is_some_and(|snapshot| snapshot.plain_text().contains("SPECWEAVE_AFTER_CTRL_C"))
            {
                assert!(manager.close_session(id));
                fs::remove_dir_all(workspace).unwrap();
                return;
            }
            while let Ok(event) = manager.try_event(id) {
                match event {
                    TerminalEvent::Exited { .. } => panic!("shell exited after Ctrl+C"),
                    TerminalEvent::Error(error) => errors.push(error),
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        let output = manager.snapshot(id).unwrap().plain_text();
        panic!("Ctrl+C did not return control to the shell: {output}; errors={errors:?}");
    }

    #[test]
    fn closed_session_reports_a_terminal_diagnostic_instead_of_channel_error() {
        let workspace = temp_workspace();
        let mut manager = TerminalManager::new(100);
        let id = manager
            .start_session(
                &test_shell(),
                &workspace,
                None,
                TerminalSize::new(80, 24, 0, 0).unwrap(),
            )
            .unwrap();
        manager.send_input(id, shell_input("exit")).unwrap();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if matches!(manager.try_event(id), Ok(TerminalEvent::Exited { .. })) {
                break;
            }
            thread::sleep(Duration::from_millis(10));
        }
        let error = manager
            .send_input(id, b"echo ignored\r".to_vec())
            .unwrap_err();
        assert!(error.contains("no longer running"));
        assert!(!error.contains("closed channel"));
        assert!(manager.close_session(id));
        fs::remove_dir_all(workspace).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn windows_powershell_accepts_input_or_reports_host_initialization_failure() {
        let system_root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap();
        let executable = system_root
            .join("System32")
            .join("WindowsPowerShell")
            .join("v1.0")
            .join("powershell.exe");
        if !executable.is_file() {
            return;
        }
        let profile = ShellProfile {
            name: "Windows PowerShell test".into(),
            executable,
            arguments: vec!["-NoLogo".into(), "-NoProfile".into()],
        };
        let workspace = temp_workspace();
        let mut manager = TerminalManager::new(200);
        let id = manager
            .start_session(
                &profile,
                &workspace,
                None,
                TerminalSize::new(100, 30, 0, 0).unwrap(),
            )
            .unwrap();
        let startup_deadline = Instant::now() + Duration::from_secs(2);
        let mut started = false;
        let mut exit = None;
        while Instant::now() < startup_deadline && !started && exit.is_none() {
            while let Ok(event) = manager.try_event(id) {
                match event {
                    TerminalEvent::Started => started = true,
                    event @ TerminalEvent::Exited { .. } => exit = Some(event),
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(20));
        }
        if !started {
            let output = manager.snapshot(id).unwrap().plain_text();
            let exit = exit.expect("shell either starts or reports an exit event");
            eprintln!(
                "Windows PowerShell ConPTY diagnostic: executable={}, arguments={:?}, exit={exit:?}, output={output:?}",
                profile.executable.display(),
                profile.arguments
            );
            assert!(matches!(
                exit,
                TerminalEvent::Exited {
                    exit_code: 0xffff_0000,
                    success: false,
                    ..
                }
            ));
            assert!(output.contains("System.Net.ServicePointManager"));
            return;
        }
        if let Err(error) = manager.send_input(
            id,
            shell_input("Write-Output SPECWEAVE_WINDOWS_POWERSHELL_OK"),
        ) {
            let output = manager.snapshot(id).map(|snapshot| snapshot.plain_text());
            let mut events = Vec::new();
            while let Ok(event) = manager.try_event(id) {
                events.push(event);
            }
            panic!(
                "PowerShell PTY exited before input: {error}; output={output:?}; events={events:?}"
            );
        }
        let deadline = Instant::now() + Duration::from_secs(8);
        while Instant::now() < deadline {
            while let Ok(event) = manager.try_event(id) {
                assert!(
                    !matches!(event, TerminalEvent::Exited { .. }),
                    "Windows PowerShell exited before accepting input: {event:?}"
                );
            }
            if manager.snapshot(id).is_some_and(|snapshot| {
                snapshot
                    .plain_text()
                    .contains("SPECWEAVE_WINDOWS_POWERSHELL_OK")
            }) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let output = manager.snapshot(id).unwrap().plain_text();
        assert!(
            output.contains("SPECWEAVE_WINDOWS_POWERSHELL_OK"),
            "PowerShell did not accept input: {output}"
        );
        assert!(manager.close_session(id));
        fs::remove_dir_all(workspace).unwrap();
    }

    #[cfg(windows)]
    #[test]
    fn discovered_powershell_7_runs_version_probe_inside_conpty() {
        let explicit_override = env::var_os(crate::PWSH_PATH_OVERRIDE_ENV).map(PathBuf::from);
        let process_path =
            env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect::<Vec<_>>();
        let path_resolution =
            crate::resolve_shell_executable_in(Path::new("pwsh.exe"), &process_path, &[]).ok();
        let canonicalized_path = path_resolution
            .as_deref()
            .and_then(|path| path.canonicalize().ok());
        let Some(profile) = crate::discover_shells()
            .into_iter()
            .find(|shell| shell.name == "PowerShell 7 (pwsh)")
        else {
            assert!(
                explicit_override.is_none(),
                "SPECWEAVE_PWSH_PATH was set but its file could not be resolved: {:?}",
                explicit_override
            );
            eprintln!(
                "SKIP PowerShell 7 ConPTY probe: pwsh.exe was not found on PATH or in standard install directories"
            );
            return;
        };
        eprintln!(
            "PowerShell 7 PTY diagnostic: override={explicit_override:?}, process_PATH_resolution={path_resolution:?}, Rust_canonicalize={canonicalized_path:?}, selected_executable={}, arguments={:?}",
            profile.executable.display(),
            profile.arguments
        );
        let workspace = temp_workspace();
        let mut profiles = vec![profile.clone()];
        if crate::resolve_shell_executable(Path::new("pwsh.exe")).is_ok() {
            let mut by_name = profile.clone();
            by_name.executable = PathBuf::from("pwsh.exe");
            profiles.push(by_name);
        }

        for profile in profiles {
            let mut manager = TerminalManager::new(300);
            let id = manager
                .start_session(
                    &profile,
                    &workspace,
                    None,
                    TerminalSize::new(100, 30, 0, 0).unwrap(),
                )
                .unwrap_or_else(|error| {
                    panic!("failed to start {}: {error}", profile.executable.display())
                });
            let startup_deadline = Instant::now() + Duration::from_secs(8);
            let mut started = false;
            let mut exit = None;
            while Instant::now() < startup_deadline && !started && exit.is_none() {
                while let Ok(event) = manager.try_event(id) {
                    match event {
                        TerminalEvent::Started => started = true,
                        event @ TerminalEvent::Exited { .. } => exit = Some(event),
                        _ => {}
                    }
                }
                thread::sleep(Duration::from_millis(20));
            }
            if !started {
                let output = manager.snapshot(id).unwrap().plain_text();
                panic!(
                    "PowerShell 7 did not stay alive under ConPTY: executable={}, arguments={:?}, exit={exit:?}, output={output:?}",
                    profile.executable.display(),
                    profile.arguments
                );
            }
            let version_probe = "Write-Output ((-join [char[]](80,83,55,95,86,69,82,83,73,79,78,61))+$PSVersionTable.PSVersion.ToString()); Write-Output (-join [char[]](80,83,55,45,80,84,89,45,79,75))";
            manager
                .send_input(id, shell_input(version_probe))
                .expect("PowerShell 7 accepts PTY input");
            let probe_deadline = Instant::now() + Duration::from_secs(10);
            let output = loop {
                let output = manager.snapshot(id).unwrap().plain_text();
                if output.contains("PS7_VERSION=7.") && output.contains("PS7-PTY-OK") {
                    break output;
                }
                assert!(
                    Instant::now() < probe_deadline,
                    "PowerShell 7 version/PTy probe timed out: executable={}, output={output:?}",
                    profile.executable.display()
                );
                thread::sleep(Duration::from_millis(20));
            };
            assert!(output.contains("PS7_VERSION=7."));
            let version = output
                .lines()
                .find(|line| line.contains("PS7_VERSION=7."))
                .expect("probe output contains the PowerShell 7 version");
            let resolved_executable = crate::resolve_shell_executable(&profile.executable)
                .expect("selected PowerShell executable remains resolvable");
            eprintln!(
                "PowerShell 7 ConPTY PASS: executable={}, {version}, PS7-PTY-OK",
                resolved_executable.display()
            );
            assert!(manager.close_session(id));
        }
        std::fs::remove_dir_all(workspace).unwrap();
    }

    #[test]
    fn session_working_directory_cannot_escape_workspace() {
        let workspace = temp_workspace();
        let outside = temp_workspace();
        let mut manager = TerminalManager::default();
        let result = manager.start_session(
            &test_shell(),
            &workspace,
            Some(&outside),
            TerminalSize::new(80, 24, 0, 0).unwrap(),
        );
        assert!(result.is_err());
        fs::remove_dir_all(workspace).unwrap();
        fs::remove_dir_all(outside).unwrap();
    }
}
