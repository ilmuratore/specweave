# Tracker

## P0 bootstrap and preservation
- Maintainer-reported and previously inspected outcomes (repository transfer/history, Release deployment, copied library, deduplication aliases, migrated production DB and 32,600 legacy labels) remain maintainer-verified, not re-executed by this task.
- P0 remains **PARTIAL** for administrative completion and historical cleanup. Production library/database and the prototype were not modified in this work.
- The old D0 technical verdict remains **NON PASS** with administrative acceptance-with-limitations; the password-required PDF test failure and unavailable historical SHA256 baseline remain preserved in local audit history.

## A2 native knowledge engine — PARTIAL
- **PASS (Windows only):** replaced system SQLite FFI with bundled `rusqlite 0.44.0`, FTS5 and backup features; offline build/test succeeds with Rust 1.99.1. Workspace MSRV is 1.96, the highest declared dependency requirement found in Cargo metadata. Linux/macOS are unverified.
- **PASS (implemented formats, bounded):** parser adapters use lopdf, calamine, zip, quick-xml and scraper for PDF text, XLS/XLSX/XLSB/ODS workbooks, ZIP members, XML, static HTML, JSON, CSV, UTF-8 text and selected source/configuration types. Parser metadata reports extraction state and limitations; it is not authenticity or currency verification.
- **PASS (clean local validation):** initialized a new ignored test database from the active library without using or modifying production DB. Real library contained 76 files / 4,519,009,700 bytes; 69 documents were indexed into 31,055 pages, 31,051 chunks and labels. Five files exceeded the 16 MiB parser input limit; two ZIP archives exceeded the aggregate expansion cap and were reported as failed. SQLite integrity was `ok`, foreign-key violations 0.
- **PASS (incremental repeat):** second scan saw 76 unchanged files, reindexed 0, and reused all 69 indexed revisions. The scanner still hashes files on each pass to detect edits whose size/timestamp did not change.
- **PASS (search smoke):** local FTS searches returned results for INVLPGB, x2APIC, Secure Boot and xHCI; a persistent label resolved to its document, revision hash, page locator and excerpt.
- **PARTIAL:** PDF graphical rendering, OCR, printed page numbering, rich document metadata extraction, password acquisition, and complex protected/damaged documents. ZIP nested archives are not recursively opened; unsupported members are skipped and safety-limit violations are explicit. Full repository/snapshot metadata, licenses, and symbol parsing are not implemented.
- **NOT STARTED:** official-source discovery, online revision checks and update monitoring (future A6).
- **LIMITATION RETAINED:** historical D0 password-required encrypted-PDF regression test failure remains recorded; new synthetic parser tests distinguish blank-password access from genuinely required passwords.

## A3 native desktop — PARTIAL
- **PASS (Windows build/startup):** native eframe/egui + egui_dock application builds in Debug and Release. A GUI process stayed open for 6 seconds and exposed a non-zero native window handle while connected read-only to the clean local database.
- Implemented real inventory/dashboard, library listing, FTS search, label selection/reference view, workspace Git status, configurable library/database/workspace paths and parser input limit, and background indexing with progress/cancellation controls.
- **PARTIAL / NOT VERIFIED:** PDF graphic rendering is not connected; reader displays indexed text/reference only. Archive browsing, symbol navigation, external editor integration, accessibility and High-DPI usability were not interactively validated. Automated user interaction is not claimed.
- PowerShell deployment script syntax parsed, but execution was **NOT RUN** because this host's PowerShell execution policy blocks scripts. Production deployment was intentionally not attempted in this workspace.

## Verification run in this workspace
- No commit or push was created: the managed filesystem denied creation of `.git/index.lock` (`Permission denied`). No alternate workspace or staging repository was created.
- `cargo fmt --all -- --check`: PASS
- `cargo clippy --offline --workspace --all-targets -- -D warnings`: PASS
- `cargo build --offline --workspace`: PASS
- `cargo build --offline --workspace --release`: PASS
- `cargo test --offline --workspace`: PASS, 21 tests total (including one synthetic CLI integration test); doc-test suites had no tests.
- GUI `--version`/process startup: PASS; interactive pane behavior not fully exercised.
- Local Release deployment smoke via PowerShell: NOT RUN (execution policy block); production root untouched.

## Preserved A0/A1 limitations
- A0 technical verdict remains NON PASS with administrative ACCEPTED WITH LIMITATIONS: the password-required encrypted-PDF regression test remained failed, and the historical D0 SHA256 baseline was unrecoverable.
- A1 verdict remains PARTIAL. The 77-source A0 hash manifest was reused, not physically rehashed in A1; live legacy database binary hash drifted while all 35 logical tables matched the read-only snapshot.
- The prior Windows system SQLite backend has been replaced in the new A2 code; portability beyond tested Windows remains unverified.

Local reports, real-library inventory/hashes, test logs, and clean database are excluded from Git under `docs/reports/` and `data/`.

## A3-R1 deep refactor — IMPLEMENTED; maintainer graphical acceptance pending
- Consolidated ordinary runtime persistence on the native Studio schema and the `StudioApplication` service boundary. Legacy DB access remains isolated to explicit migration APIs/commands.
- GUI and CLI use the same typed application APIs for statistics, document listing, search, labels, revisions, archives, source resolution, workspace status, and library indexing. Removed frontend SQL access and duplicate index orchestration.
- Fixed native page-reference resolution, database reconnect invalidation, indexing completion progress reset, settings write replacement handling, and background worker cancellation/start errors.
- Added synthetic application E2E tests for connection/reconnection, dashboard/library data, search, label/reference resolution, metadata/revisions, archive listing, indexing, cancellation, and explicit connection errors.
- Validation on this Windows host with vendored dependencies: fmt, offline locked Clippy, Debug build, Release build, and all 24 tests PASS. No production DB/library was changed. UI visual acceptance is pending maintainer review; graphical PDF rendering remains unsupported.
- Preserve the pre-existing untracked dependency-bootstrap documentation. Do not begin A4 before maintainer acceptance.

## A4 native editor and workspace — IMPLEMENTED WITH LIMITATIONS
- Added `studio-editor` with lazy workspace traversal that rejects paths outside the canonical root and skips symlinks/reparse points, bounded UTF-8 editing, homogeneous newline/BOM preservation, external-change checks, safe explicit saves, document search/replace and line navigation.
- Added editor/workspace/source APIs to `studio-app`; code indexing is separated from technical documents. Code search results include workspace identity, and opening is refused when the active workspace does not match.
- GUI includes file tabs, basic syntax coloring, line numbers, Ctrl+S, unsaved prompts, source result navigation, Git branch/HEAD/remote/status, and configurable excluded directory names/extensions. Functional panes reopen on navigation without duplicates; reset restores all panes. Saved layout contains open pane order only, not dock split geometry.
- Official-source registry persists scope, publisher, identifiers, revision/date, URLs, hash/cache headers, license/restrictions, and verification state. Local staging validates size, format signature, and SHA256 while explicitly not claiming authenticity. Network source checks return UNSUPPORTED; no remote download, automatic activation, periodic checks, or notifications.
- **NOT VERIFIED:** full LSP against rust-analyzer; PATH resolves a rustup shim and the Rust component is absent. The real-server integration test is ignored; synthetic JSON-RPC framing passes.
- **GUI smoke PASS:** Debug GUI stayed alive and exposed native window handle `1249450`; no interactive widget automation or maintainer usability acceptance is claimed.
- **Automated verification PASS:** fmt, offline locked Clippy, workspace tests (35 passed, 1 ignored), Debug/Release builds, and `git diff --check`. Tests use synthetic data; production database/library untouched.
- A4-R1 task outputs and test evidence are in `A4-REPORT.md` and `A4-TEST-RESULTS.json`. No A5 work started.

## A4-R1 IDE layout and editor corrections — IMPLEMENTED; maintainer graphical verification pending
- Verified branch `a2/native-knowledge-engine`, initial HEAD `a7b168a71e488a5dca7ea7235301585b1a43cb66`, and clean tracked working tree. Existing untracked A3/A4 reports and development notes were preserved.
- Replaced one-directory-at-a-time navigation with a persistent, resizable left project tree: lazy expansion, nested indentation, file-type glyphs, selection, double-click open, refresh, saved expansion/selection, and existing filesystem protections.
- Added File/Edit/View/Project/Windows/Help menus; database controls remain in Settings. Default/reset docking shows Editor only; other panes remain available from compact navigation and Windows menu.
- Mixed LF/CRLF/CR UTF-8 files open read-only; original bytes remain unchanged on open and no-op save. Explicit LF/CRLF conversion enables editing. LF, CRLF, CR, UTF-8 BOM, empty files, and missing final newline are tested.
- Synthetic application-service test opens Rust, TOML, and Markdown. Pane close/reopen/no-duplicate tests remain passing. No test writes to Torven or production data.
- **Pending maintainer acceptance:** visual verification of navigation, file opening, and menus is required before A5. A5 was not started.

## A4-R2 IDE consolidation, accessibility and reader — PARTIAL; maintainer interaction pending
- Verified current baseline before changes: branch `a2/native-knowledge-engine`, HEAD `542993daeb24692366db177f239e80846d386ab1`; preserved existing untracked A3/A4 reports and `docs/development/`.
- Added `StudioApplication::first_document_reference` for current-revision label resolution. Library selection and document search now activate Reader; code search selection opens the matching workspace file and navigates to its recorded line. A synthetic E2E assertion checks stable label, revision and SHA correspondence.
- Added persistent appearance settings for 100/125/150/175/200% UI scale, interface/editor/reader font sizes and high-contrast text, plus View zoom menu actions and keyboard shortcuts.
- **PARTIAL:** PDF graphical rendering, advanced syntax highlighting, full `egui_dock` geometry serialization, native file/folder dialogs, and real rust-analyzer operation require bootstrap dependencies not in `.vendor`. A direct offline probe of `egui_dock/serde` failed on missing transitive package `enumn` (required by `accesskit 0.25.2`). The existing indexed-text Reader remains the explicit PDF fallback. No new dependency was installed or declared.
- Bootstrap candidates, feature/MSRV/license checks and maintainer PowerShell commands are recorded in `A4-R2-REPORT.md`. `rust-analyzer` component is absent; the integration test remains ignored pending a real tool.
- Automated checks on this Windows host with vendored dependencies: fmt, offline locked Clippy, tests, Debug build, Release build and `git diff --check` PASS; 39 passed, 1 ignored. GUI interaction was not exercised; maintainer visual acceptance remains pending. No A5 work started.
