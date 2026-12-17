//! Native PTY sessions and terminal emulation, independent of the GUI.

use std::{env, path::PathBuf};

mod pty;
mod screen;

pub use pty::{TerminalEvent, TerminalManager, TerminalSessionId};
pub use screen::{TerminalCell, TerminalColor, TerminalSnapshot, terminal_snapshot};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalSize {
    pub columns: u16,
    pub rows: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
}

impl TerminalSize {
    pub fn new(columns: u16, rows: u16, pixel_width: u16, pixel_height: u16) -> Option<Self> {
        (columns > 0 && rows > 0).then_some(Self {
            columns,
            rows,
            pixel_width,
            pixel_height,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShellProfile {
    pub name: String,
    pub executable: PathBuf,
    pub arguments: Vec<String>,
}

/// Finds common interactive shells on PATH without starting them.
pub fn discover_shells() -> Vec<ShellProfile> {
    let candidates: &[(&str, &[&str], &[&str])] = if cfg!(windows) {
        &[
            (
                "PowerShell 7 (pwsh)",
                &["pwsh.exe", "pwsh"],
                &["-NoLogo", "-NoProfile"],
            ),
            (
                "Windows PowerShell",
                &["powershell.exe", "powershell"],
                &["-NoLogo", "-NoProfile"],
            ),
            ("Command Prompt", &["cmd.exe", "cmd"], &[]),
        ]
    } else {
        &[
            ("PowerShell 7 (pwsh)", &["pwsh"], &["-NoLogo", "-NoProfile"]),
            ("Bash", &["bash"], &["-i"]),
            ("Zsh", &["zsh"], &["-i"]),
            ("Fish", &["fish"], &[]),
            ("POSIX shell", &["sh"], &["-i"]),
        ]
    };
    let path_entries: Vec<PathBuf> =
        env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    let mut shells = Vec::new();
    for (name, names, arguments) in candidates {
        if let Some(executable) = path_entries
            .iter()
            .flat_map(|directory| names.iter().map(move |name| directory.join(name)))
            .find_map(|candidate| candidate.canonicalize().ok())
        {
            shells.push(ShellProfile {
                name: (*name).to_owned(),
                executable,
                arguments: arguments.iter().map(|arg| (*arg).to_owned()).collect(),
            });
        }
    }
    shells
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_size_rejects_zero_dimensions() {
        assert!(TerminalSize::new(0, 24, 0, 0).is_none());
        assert_eq!(TerminalSize::new(80, 24, 800, 480).unwrap().columns, 80);
    }

    #[test]
    fn shell_discovery_only_returns_existing_executables() {
        for shell in discover_shells() {
            assert!(shell.executable.is_absolute());
            assert!(shell.executable.is_file());
        }
    }
}
