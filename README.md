# SpecWeave Studio

SpecWeave Studio is a local-first, modular Rust knowledge and engineering workspace. Version: `0.1.0-alpha`.

## Current capabilities

- Rust CLI for inventory, FTS5 search, document labels, database verification/backup, and read-only local Git status.
- Native SQLite schema with transactional migration and immutable document revisions.
- Recursive scanner with streaming SHA256, exact-duplicate identification, path-move recognition, size/depth/file-count limits, symlink skipping, and resumable checkpoints.
- Text indexing for UTF-8 Markdown, plain text, and selected source/configuration files. Code and technical text are stored with distinct source types.

PDF, ZIP/archive, XLSX, HTML structure parsing, OCR, automatic source discovery, GUI, and cross-platform packaging are not implemented. Unsupported inputs are reported as unsupported; no extraction success is simulated.

## Local build

Use Rust stable. Cargo dependencies are locked in `Cargo.lock`.

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace
cargo build --workspace --release
cargo test --workspace
```

The local PowerShell tooling under `scripts/` requires PowerShell 7.4+. The system used for the current staging build has Windows PowerShell 5.1, so those scripts were syntax-checked but not run. Runtime SQLite support has only been verified on Windows.

## CLI examples

```text
specweave --database PATH init
specweave --database PATH index LIBRARY_ROOT --library LIBRARY_ID --cache CACHE_JSON
specweave --database PATH studio-verify --json
specweave --database PATH studio-search "memory ordering"
```

Provide database, library, and cache locations explicitly. The index command parses only the documented UTF-8 text types and records unsupported formats in its scan report. The initial release contains a CLI only; it has no GUI.

## Privacy and licensing

Processing is local; files are not uploaded. Private databases and libraries must stay outside the source repository. No license has been approved or applied. MIT OR Apache-2.0 remains a proposal pending maintainer approval.
