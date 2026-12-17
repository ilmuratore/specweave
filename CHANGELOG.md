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

### A6-R1
- Added configurable official catalog discovery using bounded HTML-anchor and JSON-feed connectors, explicit candidate status, persistent discovery history, and filtered local coverage reports.
- Added read-only library/database audit CLI support and a PowerShell workflow for isolated staging reindex of selected archives.
- Portal reachability, complete catalog coverage, desktop notifications, bulk candidate download, and full library reindex remain unverified or incomplete.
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
- Added the native PTY backend from the maintainer-provided vendor bootstrap. Windows session tests pass; Linux validation remains pending.
- Workspace fmt, Clippy, tests, Debug/Release builds, PDFium fixture rendering, and diff whitespace check passed on Windows. Interactive GUI review and Linux validation remain pending.

### A6 (partial)
- Added a persistent official-source registry with provenance, revision and activity records, HTTPS conditional checks, bounded staged downloads, retry/redirect/DNS controls, integrity and format validation, resumable transfer metadata, quarantine, explicit indexing, and retained revisions.
- Added optional in-process periodic checks; interval zero disables them and scheduled downloads require per-source maintainer authorization.
- ZIP parsing from a file now processes members progressively and reports partial results when safety limits are reached.
- Added synthetic tests for acquisition failures/retries, cancellation, redirects, resume, revision retention, indexing and bounded ZIP handling. Live official-source discovery, catalog connectors, production-library reindexing, desktop notifications, and context-pack APIs remain incomplete.

### A7.1–A7.3
- Added `studio-ai` with local Ollama and OpenAI-compatible provider adapters, model discovery, streaming generation, explicit remote disclosure authorization, and typed cancellation/errors.
- Added a versioned SQLite vector sidecar, deterministic batch embedding reuse, exact cosine search, FTS5/vector rank fusion, context budgeting, source-bound citations, and a minimal asynchronous AI pane.
- Added synthetic local HTTP/provider and application E2E tests. Real Ollama/model availability, production-library embedding, MSRV 1.96, cloud use, and Linux/macOS remain unverified.

### A6-R2 and A7.4
- Separated versioned official-source and discovery-catalog persistence with non-destructive migration, retained backups, atomic writes, stale-writer protection, and path diagnostics. The shared-path cause of the reported missing-`sources` error is covered by synthetic tests.
- Classified and deduplicated catalog candidates using explicit evidence and scope; only identified, relevant technical publications can be reported missing. Added explicit selected-candidate batch acquisition through the existing pipeline.
- Improved RAG subtopic retrieval and same-revision context expansion; exposed Ollama model digests/context settings; added context inspection and readable source citations.
- Technical answer correctness and semantic entailment are not automatically verified. Real portal discovery and real-model quality checks remain pending; see local reports in `docs/reports/`.

### A6-R3 and A7.5
- Separated lifecycle availability, indexing, integrity, update, and authenticity evidence; added source resource-kind/exclusion handling, logical revision grouping, safer acquisition eligibility, and detailed path errors.
- Added ASK/ANALYZE/EDIT assistant modes, bounded opt-in editor context, persisted local conversations, context inspection, and an explicitly approved hash-checked edit proposal flow.
- Workspace verification: 125 tests passed, 0 failed, 2 ignored; fmt, Clippy, Debug/Release builds and whitespace check passed. Live portals, real-model quality, production data reconciliation, and GUI acceptance remain unverified.
