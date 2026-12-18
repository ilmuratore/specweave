//! Native PTY sessions and terminal emulation, independent of the GUI.

use std::{env, path::PathBuf};

/// Optional full `pwsh` path override for deterministic diagnostics and tests.
pub const PWSH_PATH_OVERRIDE_ENV: &str = "SPECWEAVE_PWSH_PATH";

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

pub(crate) fn resolve_shell_executable(executable: &std::path::Path) -> Result<PathBuf, String> {
    let path_entries: Vec<PathBuf> =
        env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    let standard_directories = powershell_install_directories();
    resolve_shell_executable_in(executable, &path_entries, &standard_directories)
}

pub(crate) fn resolve_shell_executable_in(
    executable: &std::path::Path,
    path_entries: &[PathBuf],
    standard_directories: &[PathBuf],
) -> Result<PathBuf, String> {
    if executable.is_absolute() || executable.components().count() > 1 {
        return existing_executable(executable).ok_or_else(|| {
            format!(
                "Shell executable {} is unavailable or inaccessible",
                executable.display()
            )
        });
    }
    path_entries
        .iter()
        .chain(standard_directories.iter())
        .map(|directory| directory.join(executable))
        .find_map(|candidate| existing_executable(&candidate))
        .ok_or_else(|| {
            format!(
                "Shell executable {} was not found on PATH",
                executable.display()
            )
        })
}

fn existing_executable(candidate: &std::path::Path) -> Option<PathBuf> {
    if !candidate.is_file() {
        return None;
    }
    if candidate.is_absolute() {
        Some(candidate.to_path_buf())
    } else {
        candidate.canonicalize().ok()
    }
}

fn is_pwsh_executable_name(candidate: &std::path::Path) -> bool {
    candidate
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case("pwsh.exe") || name == "pwsh")
}

/// Finds common interactive shells on PATH and standard install locations without starting them.
pub fn discover_shells() -> Vec<ShellProfile> {
    let path_entries: Vec<PathBuf> =
        env::split_paths(&env::var_os("PATH").unwrap_or_default()).collect();
    let install_directories = powershell_install_directories();
    let pwsh_override = env::var_os(PWSH_PATH_OVERRIDE_ENV).map(PathBuf::from);
    discover_shells_in(
        &path_entries,
        &install_directories,
        pwsh_override.as_deref(),
    )
}

fn discover_shells_in(
    path_entries: &[PathBuf],
    install_directories: &[PathBuf],
    pwsh_override: Option<&std::path::Path>,
) -> Vec<ShellProfile> {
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
    let mut shells = Vec::new();
    for (name, names, arguments) in candidates {
        let override_executable = (*name == "PowerShell 7 (pwsh)")
            .then(|| {
                pwsh_override
                    .filter(|candidate| is_pwsh_executable_name(candidate))
                    .and_then(existing_executable)
            })
            .flatten();
        let search_directories = if *name == "PowerShell 7 (pwsh)" {
            path_entries
                .iter()
                .chain(install_directories.iter())
                .collect::<Vec<_>>()
        } else {
            path_entries.iter().collect::<Vec<_>>()
        };
        if let Some(executable) = override_executable.or_else(|| {
            search_directories
                .into_iter()
                .flat_map(|directory| names.iter().map(move |name| directory.join(name)))
                .find_map(|candidate| existing_executable(&candidate))
        }) {
            shells.push(ShellProfile {
                name: (*name).to_owned(),
                executable,
                arguments: arguments.iter().map(|arg| (*arg).to_owned()).collect(),
            });
        }
    }
    shells
}

#[cfg(windows)]
fn powershell_install_directories() -> Vec<PathBuf> {
    let mut directories = Vec::new();
    for variable in ["ProgramFiles", "ProgramW6432", "ProgramFiles(x86)"] {
        if let Some(root) = env::var_os(variable).map(PathBuf::from) {
            directories.push(root.join("PowerShell").join("7"));
        }
    }
    if let Some(local_app_data) = env::var_os("LOCALAPPDATA").map(PathBuf::from) {
        directories.push(local_app_data.join("Programs").join("PowerShell").join("7"));
        directories.push(
            local_app_data
                .join("Microsoft")
                .join("WinGet")
                .join("Links"),
        );
        directories.push(local_app_data.join("Microsoft").join("WindowsApps"));
        directories.push(
            local_app_data
                .join("Microsoft")
                .join("WindowsApps")
                .join("Microsoft.PowerShell_8wekyb3d8bbwe"),
        );
    }
    directories
}

#[cfg(not(windows))]
fn powershell_install_directories() -> Vec<PathBuf> {
    Vec::new()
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

    #[test]
    fn pwsh_discovery_uses_path_and_install_directory_without_falling_back_to_5_1() {
        let root = env::temp_dir().join(format!(
            "specweave-shell-discovery-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path_directory = root.join("path");
        let install_directory = root.join("install");
        std::fs::create_dir_all(&path_directory).unwrap();
        std::fs::create_dir_all(&install_directory).unwrap();
        let pwsh_name = if cfg!(windows) { "pwsh.exe" } else { "pwsh" };
        let powershell_name = if cfg!(windows) {
            "powershell.exe"
        } else {
            "powershell"
        };
        std::fs::write(path_directory.join(powershell_name), b"not executed").unwrap();

        let shells = discover_shells_in(
            std::slice::from_ref(&path_directory),
            std::slice::from_ref(&install_directory),
            None,
        );
        assert!(
            shells
                .iter()
                .all(|shell| shell.name != "PowerShell 7 (pwsh)")
        );
        assert!(
            shells
                .iter()
                .any(|shell| shell.name == "Windows PowerShell")
                == cfg!(windows)
        );

        std::fs::write(install_directory.join(pwsh_name), b"not executed").unwrap();
        let shells = discover_shells_in(
            std::slice::from_ref(&path_directory),
            std::slice::from_ref(&install_directory),
            None,
        );
        let pwsh = shells
            .iter()
            .find(|shell| shell.name == "PowerShell 7 (pwsh)")
            .expect("pwsh in a standard install directory is discovered");
        assert_eq!(pwsh.executable, install_directory.join(pwsh_name));
        assert_eq!(pwsh.arguments, ["-NoLogo", "-NoProfile"]);

        std::fs::write(path_directory.join(pwsh_name), b"not executed").unwrap();
        let shells = discover_shells_in(
            std::slice::from_ref(&path_directory),
            std::slice::from_ref(&install_directory),
            None,
        );
        let pwsh = shells
            .iter()
            .find(|shell| shell.name == "PowerShell 7 (pwsh)")
            .expect("pwsh on PATH is discovered");
        assert_eq!(pwsh.executable, path_directory.join(pwsh_name));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shell_executable_name_resolves_only_through_process_path() {
        let root = env::temp_dir().join(format!(
            "specweave-shell-path-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let shell_name = if cfg!(windows) { "pwsh.exe" } else { "pwsh" };
        let shell_path = root.join(shell_name);
        std::fs::write(&shell_path, b"not executed").unwrap();
        assert_eq!(
            resolve_shell_executable_in(
                PathBuf::from(shell_name).as_path(),
                std::slice::from_ref(&root),
                &[],
            )
            .unwrap(),
            shell_path
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn explicit_pwsh_override_precedes_automatic_paths_and_preserves_alias_path() {
        let root = env::temp_dir().join(format!(
            "specweave-pwsh-override-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let path_directory = root.join("path");
        let install_directory = root.join("install");
        let alias_directory = root
            .join("WindowsApps")
            .join("Microsoft.PowerShell_8wekyb3d8bbwe");
        for directory in [&path_directory, &install_directory, &alias_directory] {
            std::fs::create_dir_all(directory).unwrap();
        }
        let name = if cfg!(windows) { "pwsh.exe" } else { "pwsh" };
        std::fs::write(path_directory.join(name), b"path candidate").unwrap();
        std::fs::write(install_directory.join(name), b"install candidate").unwrap();
        let alias_path = alias_directory.join(name);
        std::fs::write(&alias_path, b"explicit alias candidate").unwrap();

        let shells = discover_shells_in(
            std::slice::from_ref(&path_directory),
            std::slice::from_ref(&install_directory),
            Some(&alias_path),
        );
        let pwsh = shells
            .iter()
            .find(|shell| shell.name == "PowerShell 7 (pwsh)")
            .unwrap();
        assert_eq!(pwsh.executable, alias_path);
        assert_eq!(pwsh.arguments, ["-NoLogo", "-NoProfile"]);
        std::fs::remove_dir_all(root).unwrap();
    }
}
