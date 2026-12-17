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

The engine does not establish authenticity, publisher, current revision, license permission, or technical completeness. PDF graphical rendering and OCR are not available. Archive nesting and unsupported binary members are not processed. Remote official-source verification/download, revision monitoring, and extension hosting remain incomplete. The optional local AI and semantic retrieval path is implemented with limits recorded in the root-level `docs/reports/A7.5-REPORT.md`; real-model quality remains unverified. rust-analyzer integration is not verified. Dock persistence stores open functional panes/order, not split geometry. Linux/macOS builds are not verified.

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

Library entries and document search results activate the Reader using the indexed revision reference; PDF pages render asynchronously through a locally installed PDFium runtime after SHA256 verification, with indexed text as fallback. The editor uses syntect for bundled syntaxes, plus small in-memory TOML and PowerShell grammars (large documents fall back to plain text), native file dialogs, and persisted dock state. Real rust-analyzer operation remains blocked until a working server binary is available; see `docs/reports/A4-R2-REPORT.md`.

A5 adds an explicit Version Control pane backed by the local Git executable for branch state, changes/diffs, selective staging, commits, history, remotes, cloning, and user-triggered synchronization. Large text logs open as bounded read-only tail views. A5-R1 adds a native PTY terminal using `portable-pty` and `vt100` from the local vendored dependency set; Windows behavior is covered by synthetic session tests, while Linux remains unverified. Remote Git operations run in a cancellable background task. The PDF reader can navigate native bookmarks and render at a bounded DPI-aware resolution. Maintainer acceptance is recorded with its platform and interaction limits in `TRACKER.md`.

A6 adds a persistent official-source registry, HTTPS validation/acquisition, bounded staging, integrity checks, revision retention, explicit indexing and optional in-process periodic checks. A6-R1 adds configurable HTML/JSON catalog connectors, local coverage comparison, source-domain constrained discovery, a read-only library audit command, and isolated staged archive reindexing. Catalog link discovery is evidence of a candidate only; it does not prove authenticity, current revision, license permission, or complete coverage. Runtime access to official sites is environment-dependent; persistent desktop notifications and full library reindexing remain partial. See `TRACKER.md` for current status.

A6-R2 separates source records from discovery catalogs and hardens their versioned persistence and conservative candidate classification. A7.4 adds bounded subtopic retrieval, same-revision context expansion, model digest/context-window reporting and inspectable source citations. Citation identifier resolution is not semantic proof of an answer. Real portal coverage and real-model technical quality remain unverified; see `TRACKER.md` and the `docs/reports/`.

A6-R3 adds explicit catalog candidate resource types/exclusions, logical document revision grouping, acquisition eligibility checks, and an API that reconciles library files with indexed/source records without asserting authenticity from file presence. A7.5 adds ASK, ANALYZE, and EDIT modes: analysis context is opt-in, and edits require a preview, user approval, path checks, and content-hash validation. These lots remain partial: official portals, production-library reconciliation, real-model answer quality, and interactive acceptance are not verified. See `docs/reports/A6-R3-REPORT.md`, `docs/reports/A7.5-REPORT.md`, and `TRACKER.md` (all at repository root).
