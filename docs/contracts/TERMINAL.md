# Terminal service contract

`studio-terminal` owns terminal domain types, shell discovery, PTY process lifecycle, and terminal screen state. It provides real pseudoterminal sessions through `portable-pty`: ConPTY on Windows and a Unix PTY on Linux. A pipe-based child process is not an acceptable substitute.

## Session boundary

- Each session has a stable application ID, configured shell executable and argument vector, workspace-rooted current directory, terminal size, bounded scrollback, and explicit lifecycle state.
- Input, output, resize, scrollback, close, and exit status are typed operations. Reader/writer work runs on per-session background workers. Cancellation is a controlled close that terminates the managed child. Each session has a bounded reader queue and configurable, capped scrollback.
- The terminal parser handles ANSI SGR colors and text attributes, Unicode cells, cursor state, resizing, scrollback, and common terminal status queries. Query responses are returned to the PTY child; raw terminal bytes are not retained after parsing.
- On Windows, canonical local workspace paths are converted from the extended `\\?\` prefix before being passed as a shell working directory. This prevents `cmd.exe` from treating a local extended path as a UNC directory.
- The UI may display parser-rendered ANSI cells; raw terminal bytes, environment variables, and command input are never indexed or persisted automatically.
- Closing a session closes the PTY and terminates/waits for the directly managed child. This does not guarantee termination of arbitrary descendants spawned by that shell. Windows ConPTY and Linux PTY behavior must be tested separately; only the current host platform is verified by the current test run.
- Shell discovery only inspects the configured `PATH`; it does not execute discovered programs.

The GUI hosts multiple PTY sessions in a resizable bottom panel, supports shell selection, command/input submission, ETX interrupt, scrollback, output copy, paste through the input widget, and per-session close. The PTY backend is exercised with synthetic temporary workspaces. Linux behavior, full interactive key-sequence fidelity, and maintainer GUI acceptance remain unverified. No terminal output, commands, credentials, or environment variables are indexed or persisted automatically.
