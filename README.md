# SpecWeave Studio

SpecWeave Studio is a local-first, modular Rust workspace for technical knowledge management and software engineering. Version: `0.1.0-alpha`.

The current Rust foundation provides a command-line interface, a native SQLite/FTS5 database layer, search, workspace status, and a one-time migration path from the previous local database format. The desktop GUI, cross-platform SQLite packaging, and document extraction coverage are not yet available.

## Build and verify

Use Rust stable and Cargo. Local PowerShell scripts are provided under `scripts/`; no hosted CI is required.

```text
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace
cargo build --workspace --release
cargo test --workspace
```

The current SQLite system-library backend has only been exercised on Windows. Linux and macOS support are not verified. PDF, archive, XLSX, and broad document extraction are not implemented by this foundation.

## Data and privacy

The application is local-first. It does not upload documents or source code. User libraries, databases, caches, downloaded materials, and personal configuration must stay outside the public source repository.

## License

No license has been approved or applied. MIT OR Apache-2.0 is a proposal pending maintainer approval.
