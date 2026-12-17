# A2/A3 dependency bootstrap

Status: completed locally through the maintainer-provided Cargo vendor source. The vendor directory and local Cargo source configuration are excluded from Git.

## Verified environment

- `rustc 1.99.1 (58cf8f9c3 2026-10-13)` and `cargo 1.99.1 (5f94df478 2026-08-27)` were observed in the authorized development workspace.
- Offline Cargo metadata resolved 534 registry packages from `.vendor`; package license metadata is present for all 534 entries.
- The highest declared dependency MSRV is Rust 1.96 (`parlance 0.1.2`); egui/eframe declare 1.95. The workspace therefore declares Rust 1.96 and pins the development toolchain to 1.99.1.
- The dependency graph is pinned by `Cargo.lock`; it was built and tested with Cargo offline.

## Selected dependencies

| Area | Pinned dependency | Use |
|---|---|---|
| SQLite, FTS5, backup | `rusqlite 0.44.0` (`bundled`, `backup`) | Native Rust persistence backend |
| PDF parsing | `lopdf 0.48.0` | PDF structure and text extraction; no graphical rendering or OCR |
| Workbooks | `calamine 0.40.0` | XLS/XLSX/XLSB/ODS cell extraction where supported |
| ZIP | `zip 9.9.0` (deflate) | Bounded archive inspection |
| XML | `quick-xml 0.42.0` | XML validation and text extraction |
| HTML and catalog discovery | `scraper 0.27.0` | Static HTML parsing and bounded anchor parsing; scripts are not executed |
| Desktop UI | `eframe 0.38.1`, `egui_dock 0.23.0` | Native Rust panels and docking |

The crates declare permissive licenses in Cargo metadata, but the complete transitive license obligations and notices have not yet been audited. No project license has been selected or added.

## Reproducible offline checks

The current environment ran Cargo with the workspace toolchain and local vendored source. `.vendor`, `.dependency-bootstrap`, and `.cargo/config.toml` are private/local and must not be committed. Linux and macOS builds remain unverified.
