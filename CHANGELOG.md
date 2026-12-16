# Changelog

## 0.1.0-alpha
- Preserved the native SQLite/FTS5 schema, migration, backup, search, and local Git inspection foundation.
- Added the incremental scanner and parser adapters for text/source, JSON, XML, static HTML, CSV, workbook formats, bounded ZIP content, and PDF page text.
- Replaced the Windows-only SQLite FFI backend with bundled Rust `rusqlite` and added a native eframe/egui desktop shell.
- Added local build, validation, publication-content, and portable deployment tooling.
- The license is undecided. Linux/macOS portability, graphical PDF rendering, OCR, official-source monitoring, and full repository/symbol analysis remain unverified, incomplete, or unsupported.

## Unreleased
- Completed offline dependency bootstrap and set the workspace MSRV to the highest declared dependency requirement verified in Cargo metadata (Rust 1.96); pinned local toolchain 1.99.1.
- A2/A3 verification results and remaining limitations are maintained in local reports and tracker; private library manifests and reports are not part of repository content.
- Added the initial native workspace explorer and code editor, workspace-scoped source search references, functional pane close/reopen/reset behavior, and a persistent official-source registry with local candidate staging. Remote source verification/download and real rust-analyzer integration remain unavailable; see A4 report.

### A4-R1
- Added traditional IDE menus, a persistent lazy project tree, compact pane navigation, an editor-only default dock layout, and read-only viewing plus explicit LF/CRLF conversion for mixed-line-ending UTF-8 files.

### A4-R2
- Library documents and document-search results now activate the Reader using a current-revision label; source results activate the editor at their indexed line.
- Added persisted appearance controls for UI scale, interface/editor/reader text sizes, high contrast, and menu/keyboard zoom actions.
- Added asynchronous PDFium page rendering with source SHA256 validation, page controls, bounded texture cache, indexed-text fallback, native file dialogs, syntect highlighting, and serialized egui_dock state.
- Real rust-analyzer operation remains blocked by a rustup shim on the development host; TOML and PowerShell syntaxes are not present in the selected syntect bundle and use plain-text fallback. Interactive acceptance and production deployment remain pending.

### A5 (partial)
- Added a Git workspace service and Version Control pane for explicit clone, branch, status/diff, selective staging, commit, history, remotes, and remote synchronization actions.
- Stabilized main-window dirty-document close handling; added explicit UTF-8 log/text/extensionless opening and bounded read-only large-log views.
- Unified syntax-highlighting backgrounds and added minimal in-memory TOML and PowerShell grammars.
- Native terminal remains blocked pending the PTY dependency bootstrap. At the A5 baseline, remote Git actions were synchronous; A5-R1 below moves them into a cancellable timed background task. Full GUI acceptance is pending.

### A5-R1 (partial)
- Added asynchronous, cancellable, timed Git clone/fetch/pull/push tasks and native PDF bookmark outline navigation with a bounded DPI-aware page renderer.
- Added a reviewed manual vendor bootstrap for the real PTY backend. The backend remains unavailable until the maintainer runs the bootstrap; no shell-command executor is used as a substitute.
- Workspace fmt, Clippy, tests, Debug/Release builds, PDFium fixture rendering, and diff whitespace check passed on Windows. Interactive GUI review and Linux validation remain pending.
