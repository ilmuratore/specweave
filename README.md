# SpecWeave Studio

SpecWeave Studio is a local-first, modular Rust knowledge and engineering workspace. Current version: `0.1.0-alpha`.

## Current capabilities

- **CLI & Core Engine:** inventory, FTS5 search, persistent document labels, database integrity/backup, indexing, curated manifest validation, and read-only local Git status.
- **Persistence:** native SQLite through bundled `rusqlite` with FTS5 and backup support.
- **Indexer & Parsers:** recursive scanner with streaming SHA-256, incremental comparison, duplicate/move detection, limits, symlink skipping, progress, cancellation, and resumable checkpoints. Bounded parser adapters for PDF text, UTF-8 text/source, Markdown, HTML, XML, JSON, CSV, workbook formats, and supported text/code members of ZIP archives.
- **Desktop GUI (`eframe`/`egui` + `egui_dock`):** unified Project explorer and editor tabs, global cancellable FTS search, PDF/text reader (PDFium rendering when runtime is installed + indexed text fallback), archive status, Version Control (Git), native PTY terminal (`portable-pty` + `vt100`), local AI assistant (`ASK`/`ANALYZE`/`EDIT` modes via Ollama or OpenAI-compatible endpoints), tasks, and settings.
- **Curated Library:** versioned JSON manifest validation (path containment, file presence, revision comparison, PDF signature/parser checks, SHA-256 comparison). Web catalog discovery and automatic remote source acquisition have been removed.

## Current limitations

- The engine does not establish publisher authenticity, current revision, license permission, or technical completeness. A matching SHA-256 confirms byte agreement with the manifest only.
- PDF continuous scrolling, text selection, thumbnails, geometry search highlights, OCR, and active-render cancellation are not implemented.
- Archive nesting and unsupported binary members are not processed.
- `rust-analyzer` real-server integration is environment-dependent.
- Windows PowerShell 5.1 has a known ConPTY startup issue (`0xFFFF0000` / `System.Net.ServicePointManager`); PowerShell 7 (`pwsh`) and `cmd.exe` are distinct profiles.
- Real-model AI/RAG quality and Linux/macOS builds are not verified.
- The automated test suite was intentionally cleared during the consolidation pass and is scheduled to be rebuilt against the new service boundaries.

## Local build and verification

The workspace toolchain is pinned to Rust `1.99.1` (`rust-version = "1.96"`). Dependencies are pinned through `Cargo.lock`.

```text
cargo fmt --all -- --check
cargo clippy --offline --workspace --all-targets -- -D warnings
cargo build --offline --workspace
cargo build --offline --workspace --release
```

## CLI examples

```text
specweave --database PATH init
specweave --database PATH index LIBRARY_ROOT --library LIBRARY_ID --cache CACHE_JSON --max-text-bytes 16777216
specweave --database PATH studio-verify --json
specweave --database PATH studio-search "memory ordering"
```

## Privacy and licensing

Processing is local; documents and source code are not uploaded or executed. Keep private databases, libraries, caches, vendor sources, and credentials outside the public source repository. No project license has been approved or applied; licensing awaits maintainer approval.
