# SpecWeave Studio

SpecWeave Studio is a local-first, modular Rust knowledge and engineering workspace. Current version: `0.1.0-alpha`.

## Current capabilities

- Rust CLI for inventory, FTS5 search, persistent document labels, database integrity/backup, indexing, and read-only local Git status.
- Native SQLite through bundled `rusqlite`, with FTS5 and backup support.
- Recursive scanner with streaming SHA256, incremental comparison, duplicate/move detection, limits, symlink skipping, progress, cancellation, and resumable checkpoints.
- Bounded parser adapters for PDF text, UTF-8 text/source, Markdown, HTML, XML, JSON, CSV, workbook formats, and supported text/code members of ZIP archives.
- Native desktop GUI using eframe/egui and dockable panels for dashboard, library, search, reader, archive status, workspace, tasks, and settings.
- Native code editor and workspace explorer with safe lazy browsing, multiple file tabs, line navigation, find/replace, explicit conflict-aware saves, basic syntax coloring, Git status, workspace code indexing/search, and reopenable functional panes.
- Local official-source registry and integrity-checked local candidate staging, with clear unsupported status for remote verification/download.

The engine does not establish authenticity, publisher, current revision, license permission, or technical completeness. PDF graphical rendering and OCR are not available. Archive nesting and unsupported binary members are not processed. Remote official-source verification/download, revision monitoring, semantic search, AI services, and extension hosting are not implemented. rust-analyzer integration is not verified. Dock persistence stores open functional panes/order, not split geometry. Linux/macOS builds are not verified.

## Local build and verification

The workspace toolchain is pinned to Rust `1.99.1`; dependency-declared MSRV is `1.96`. `Cargo.lock` pins the dependency graph.

```text
cargo fmt --all -- --check
cargo clippy --offline --workspace --all-targets -- -D warnings
cargo build --offline --workspace
cargo build --offline --workspace --release
cargo test --offline --workspace
```

The commands above passed on Windows with the local Cargo vendor source. The vendor directory and local Cargo configuration are private development files and are excluded from Git. Most development PowerShell scripts require PowerShell 7.4+; `Deploy-Portable.ps1` supports 5.1+. Deployment was not run in the current environment because the execution policy blocked script invocation.

## CLI examples

```text
specweave --database PATH init
specweave --database PATH index LIBRARY_ROOT --library LIBRARY_ID --cache CACHE_JSON --max-text-bytes 16777216
specweave --database PATH studio-verify --json
specweave --database PATH studio-search "memory ordering"
```

The database, library root, and scan cache are caller-configured. The UI also lets users configure database/library/workspace paths and the maximum parser input size.

## Privacy and licensing

Processing is local; documents and source code are not uploaded or executed. Keep private databases, libraries, caches, reports, vendor sources, and credentials outside the public source repository. No project license has been approved or applied; MIT OR Apache-2.0 remains a proposal awaiting maintainer approval.

The IDE shell includes a traditional menu bar and a persistent hierarchical project explorer. Mixed-line-ending UTF-8 files can be consulted read-only and are converted only after an explicit LF/CRLF choice. The default layout opens one Editor tab; other panes are available from compact navigation and the Windows menu.

Library entries and document search results now activate the Reader using the current indexed revision reference; code search results activate the matching editor file and line. Appearance settings include interface scaling, independent editor/reader font sizes, and high-contrast text. Graphical PDF rendering, advanced syntax highlighting, full dock geometry serialization, native file dialogs, and verified rust-analyzer operation remain pending dependency bootstrap and maintainer acceptance; see `A4-R2-REPORT.md`.
