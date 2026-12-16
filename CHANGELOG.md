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
- PDF graphical rendering, advanced syntax highlighting, full dock-geometry serialization, native dialogs, and real rust-analyzer integration remain unavailable pending the maintainer's offline-vendor bootstrap and interaction review.
