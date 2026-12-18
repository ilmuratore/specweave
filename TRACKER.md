# Tracker

## Application boundary — current lot
- Base: PR #13 merge `22aaf6a322f33b2f4b7e5ea8681936f4425ebe6a`; work is isolated on `feature/application-service-workspace`.
- Extracted global full-text search into a typed, cancellable `studio-app` operation. The UI no longer runs document/code FTS synchronously from its frame callbacks. A worker owns an independent application/database connection and sends lifecycle/completion events; SQLite's progress handler observes cancellation. Completion/error events, worker panic/start failures, and cancellation are explicit.
- Regression coverage: application-operation request limits/status/completion/cancellation/error, database interruption/handler cleanup, synthetic indexed search end-to-end, and disconnected database error. Existing workspace tests remain intact.
- Not included: moving all application logic, Git/workspace inspection, library/archive reads, reader/editor calls, or AI/terminal contracts. Numerical progress is not reported because the FTS query has no reliable progress estimate. No latency benchmark or GUI acceptance is claimed.
- Next boundary work: asynchronously snapshot workspace/Git state; then bounded library/archive list and reader resolution; then AI orchestration. Measure any claimed responsiveness issue before adding caching or pagination changes.

## Project explorer and editor convergence — merged in PR #13
- Base for the merged follow-up: `22aaf6a322f33b2f4b7e5ea8681936f4425ebe6a`; implementation originated on `feature/project-explorer-editor-tabs`.
- The navigation now exposes one Project destination. The existing project tree stays lazy and explicit-refresh; project selection lives in its sidebar. Editor files are reused by canonical absolute file path, so switching projects cannot activate a different file solely because its relative path matches.
- Legacy `Workspace` dock IDs remain deserializable and are migrated into the existing Editor/Project pane. Other dock tabs and serialized dock tree are retained; old vector layouts map Workspace to Editor and de-duplicate the result. Git and Terminal remain independent dockable panes.
- Existing explicit save, dirty-tab close confirmation, main-window dirty close, and Ctrl+F editor/global precedence remain in place. Synthetic regressions cover project-specific tab reuse, layout migration, dirty state, and shortcut precedence.
- Latest Windows stable run on this branch: 104 workspace tests passed, 0 failed, 3 ignored; fmt, offline locked Clippy, Debug/Release builds, and `git diff --check` passed. Ignored tests: PDFium runtime, configured real rust-analyzer, and interactive ConPTY Ctrl+C.
- Pending maintainer GUI acceptance: select/switch a synthetic project, open two files, reopen one, edit/save, cancel and confirm dirty close, restart with an old dock layout, and verify Git/Terminal are still accessible. No GUI acceptance is inferred from automated tests.

## PowerShell 7 follow-up on PR #12
- Root cause of the false SKIP: Windows App Execution Alias paths under `WindowsApps\\Microsoft.PowerShell_8wekyb3d8bbwe` are valid files but Rust `canonicalize()` returns `None` for the alias. Discovery previously discarded that result. `Get-Command`/`where.exe` found the alias, and the Rust process PATH included its directory.
- Discovery now searches the nested PowerShell WindowsApps directory and preserves the absolute alias path after `is_file()` succeeds. It keeps `pwsh.exe` distinct from `powershell.exe`. `SPECWEAVE_PWSH_PATH` provides a deterministic explicit override for tests/diagnostics while normal PATH/install discovery remains active.
- The PTY preserves inherited `PATH` and prepends the selected executable directory. The `pwsh` profile uses `-NoLogo -NoProfile` and verifies the actual major version before a private OSC readiness marker permits the UI to report `Running`; the shell remains interactive. A version guard failure exits with code 70 and leaves original process output visible.
- Windows maintainer-host evidence: PowerShell 7.7.1 starts directly and under ConPTY. Both the explicit absolute path and automatic PATH resolution passed; PTY output contained `PS7_VERSION=7.7.1` and `PS7-PTY-OK`. Windows PowerShell 5.1 remains separately tested and reproduces `4294901760` with `System.Net.ServicePointManager` under ConPTY.
- `Get-Command` found the per-user package alias; `where.exe` returned that alias and the WindowsApps root alias. Rust PATH lookup selected the package alias; `canonicalize()` returned `None`, demonstrating the original failure. The app PATH was not stale in this run.
- Final Windows stable gates for this change: 100 tests passed, 0 failed, 3 ignored; fmt, Clippy, Debug/Release offline builds, and `git diff --check` passed. The dedicated PowerShell 7 PTY test passed with and without the explicit override.

## Historical snapshot after PR #11 merge (superseded by PR #12 and the project-explorer entry above)
- Base: `64a8db247cdc2c6e6f239288095295a9fe5b8bf2`; the current change is isolated on `feature/library-manifest-remove-discovery`.
- Product decision: web catalog discovery, HTML candidate extraction, candidate registration, source downloads/updates, and scheduled acquisition have been removed from the application and CLI. Old `Sources` dock IDs still deserialize and route to Library only for saved-layout compatibility. Obsolete settings are retained as opaque JSON fields during saves; no registry, library file, database, or user data is migrated or deleted.
- Curated manifest implementation: versioned JSON schema, release notes, added/updated/removed/replaced entries, previous-entry references, code repository commits, optional package URLs, safe local path validation, PDF signature and parser checks, SHA-256 comparison, and previous-release revision comparison. SHA-256 confirms only byte agreement with the manifest, not producer authenticity. Synthetic fixture tests only.
- Workspace/Editor convergence from PR #11 is retained. Terminal commands now enter through the focused terminal surface and are sent to the selected running PTY session; the separate command-entry field is removed. Keyboard mapping and single-line paste rejection have regression tests. Windows GUI typing/paste/Backspace/Enter/Ctrl+C acceptance was not performed in this environment and remains pending maintainer confirmation.
- `pwsh` detection is distinct from Windows PowerShell and `cmd.exe`; when absent, UI text says it was not found on PATH or in standard install directories. The PowerShell 7 PTY requirement passed on this maintainer host in the follow-up above. Windows PowerShell .NET `ServicePointManager` still fails under ConPTY as a separate compatibility issue.
- Discovery-related app modules, UI controls/state, settings controls, and CLI commands were deleted after reference search. Historical audit text below is retained as history and is not an active product requirement. The legacy layout ID and opaque old settings are intentional compatibility code; source/revision attribution in local indexing/search remains active.
- Windows / stable Rust automated gates after direct terminal input: `cargo +stable fmt --all -- --check` PASS; `cargo +stable clippy --offline --locked --workspace --all-targets -- -D warnings` PASS; `cargo +stable test --offline --locked --workspace` PASS (94 passed, 0 failed, 3 ignored); offline locked Debug and Release workspace builds PASS; `git diff --check` PASS. Ignored tests: real rust-analyzer, PDFium runtime, and interactive Windows Ctrl+C acceptance.

### Manual Windows acceptance still required
1. Launch the app in an isolated synthetic workspace. Start `cmd.exe`, type `echo input-check`, use Backspace, press Enter, and confirm output.
2. Paste a harmless command, create and rename a second session, switch between both, resize the dock panel, and close one session.
3. Run `ping -n 20 127.0.0.1`, use the terminal Ctrl+C control, and confirm only the foreground command stops while the app and session remain available.
4. Select Windows PowerShell and `pwsh` only when installed; startup state must report failure accurately. If `pwsh` is absent, confirm the availability message and `cmd.exe` still works.
5. In Library/manifest CLI, use a throwaway synthetic directory and manifest; never point the check at the production library for acceptance.

## Follow-up after PR #10 — terminal, discovery, workspace/editor, shortcuts

- Base verified locally: `eb474da2c59372317f07b0a4ed7770ebcec3936d` (PR #10 merged).
- Windows ConPTY reproduction: Windows PowerShell reports `System.Net.ServicePointManager` and exits with `0xFFFF0000` before the PTY reports Started. `-NoProfile` and omitting `TERM`/`COLORTERM` did not resolve it. The UI now reports startup failure explicitly and preserves `cmd.exe` as an available shell. Manual PowerShell acceptance remains OPEN.
- Shell choices now distinguish PowerShell 7 (`pwsh`), Windows PowerShell, and Command Prompt; terminal rename, multiple sessions, workspace start directory, resizing, close, and closed-channel reporting are covered by tests. Foreground Ctrl+C did not interrupt `ping` through ConPTY ETX on this host. The Windows interactive test is intentionally ignored pending a reliable PTY control-event implementation and maintainer rerun; Ctrl+C is NOT ACCEPTED.
- Catalog task panic payloads are returned as explicit errors. Synthetic HTTP 403 discovery is classified as restricted access with no candidate registration or retry. Default AMD, NVIDIA, and Radeon GPUOpen catalog links were corrected; user-saved catalog settings are not migrated or overwritten. No vendor portal was live-tested.
- Workspace exposes already-open editor files and reactivates an existing tab when opening a file again. Dock pane IDs/layout persistence are unchanged. Ctrl+F goes to global search except when editor text is focused, where editor Find wins.
- Checks on this branch: `cargo +stable fmt --all -- --check` PASS; `cargo +stable clippy --offline --locked --workspace --all-targets -- -D warnings` PASS; `cargo +stable test --offline --locked --workspace` PASS (166 passed, 0 failed, 4 ignored); Debug and Release offline workspace builds PASS; `git diff --check` PASS. Ignored tests: Release scale benchmark, configured rust-analyzer integration, PDFium runtime, and Windows interactive Ctrl+C. The Windows Ctrl+C test was explicitly attempted before being ignored and did not interrupt a foreground `ping`.
- GUI interaction was NOT RUN. The Windows PowerShell PTY diagnostic test passed by reproducing and checking the failure branch; it did not establish a working interactive PowerShell session. Check catalog 403 behavior is synthetic loopback only.

### Remaining acceptance

- Windows manual: launch each available shell; type and execute a command; verify workspace directory, two sessions, rename, resize, close, and Ctrl+C returning from a foreground command. For Windows PowerShell, record the exact .NET startup diagnostic; do not mark PASS unless input works. Check `pwsh` separately if installed.
- Workspace/editor: open two files from the tree, re-open the first and confirm tab reuse, edit/save/dirty close, then restore a previously saved dock layout.
- Search: Ctrl+F from normal UI opens global search and runs the current query; Ctrl+F with editor text focus opens editor Find without stealing to global search.
- Discovery: a 403 shows access restriction independently of worker panic/error; no retries or acquisition are attempted.

## Current status after PR #9 merge
- Current base verified for this work: `14dc49008575ee3fd22d22f905f2e626614cd521`; PRs #5-#9 are part of the current application line. The six C3 wireframes are reviewed as input, but maintainer visual approval is still pending.
- Baseline on Windows / Rust 1.99.1 before edits: fmt, Clippy, Debug and Release build PASS; workspace tests 153 passed, 0 failed, 3 ignored. The maintainer's just-completed PC results were not included in the task context, so a numeric comparison is unavailable.
- This work adds a grouped text navigation, moves Terminal into the persisted `egui_dock` pane registry without changing existing pane IDs, caches source registry/local reconciliation and filter/sort results until inputs change, adds large-control and high-contrast affordances, and uses NUL-delimited Git status parsing.
- A real official `rust-analyzer` 1.99.1 executable was present in the configured stable toolchain. The LSP client no longer passes the rejected `--stdio` flag; Windows file URIs strip the extended path prefix and encode reserved characters; pull diagnostics are supported. The existing real-server regression was run explicitly against a synthetic workspace and passed.
- Source summaries and sorting now refresh on registry/database/library path changes, source operations, indexing completion, or an explicit refresh. Search/filter/pagination results are cached by their full filter/sort key. Regression coverage uses a 10,000-group synthetic set and legacy registry JSON.
- Repeated current-branch Release benchmark (Windows, stable Rust 1.99.1; 12,000 sources/revisions for 10,000 logical documents, and 60,000 sources/revisions for 50,000 documents): grouping 40 ms / 245 ms, indexed matching 10 ms / 74 ms. Command: `$env:SPECWEAVE_SCALE_COUNTS='10000,50000'; cargo +stable test --offline --locked --release --package studio-app benchmark_registered_library_grouping_and_matching_release -- --ignored --nocapture`. Results vary by host; these are measurements, not test thresholds.
- Remaining for C3/manual acceptance: overall page hierarchy and visual system across all six areas still need maintainer review; graphical interaction was unavailable here. PDF continuous scrolling, text selection, geometry search highlights, thumbnails, and active-render cancellation remain unimplemented; OCR and protected-file parsing remain unsupported. PDFium runtime verification is still environment-dependent.
- Scheduled source monitoring now waits the configured interval after startup or cancellation before its first check. It still requires a positive schedule and per-source authorization for updates. No live portal or production data was used in tests.
- Current branch automated suite after edits: 158 passed, 0 failed, 3 ignored. One ignored-by-default LSP test was separately executed and passed; the PDFium runtime test remains ignored. Exact current-branch gate results are recorded in the PR.

## C2 document/source lifecycle and C3 wireframe handoff
- PRs #6, #7, and #8 are merged. C2 retains logical document grouping, source-specific actions, revision history, bounded verification batches, cancellation, hash-checked re-index retry, and forward-compatible source-registry JSON fields.
- Scale run on Windows / Rust 1.99.1 Release with synthetic 10k and 50k logical-document sets: the base implementation measured grouping at 583 ms / 19,073 ms and per-group local matching at 1,032 ms / 134,540 ms. The shared source/revision and ID/hash indexes measured 43 ms / 256 ms grouping and 10 ms / 73 ms matching. Measurements and reproduction command are in `docs/development/active/C2-C3-WIREFRAMES.md`; CPU/RAM inventory was unavailable because WMI access was denied.
- The optimized matcher is checked against reference results for 10,000 logical documents. Filter, page-window, revision-history, and ambiguous-order regressions use synthetic data. Interactive GUI acceptance remains pending; no claim of maintainer acceptance is made.
- Six static C3 proposals are in `docs/development/active/C3-WIREFRAMES.html`, with review rules and acceptance checklist in `docs/development/active/C2-C3-WIREFRAMES.md`. All six wireframes await maintainer review before visual implementation.
- No production library, registry, database, model, or live vendor portal was accessed. HTTPS and hashes remain separate from publisher authenticity.

## C0/C1 deep cleanup — in progress
- Updated base: `01c74d7389dfc84a1b8c8fb2858cb02ffce3eba7`; PR #1, #3, and #4 merge commits are reachable. This work is on `cleanup/c0-c1-codebase`.
- Refactored the UI module boundary: assistant task orchestration, context filtering, conversation persistence, and citation presentation now live in `crates/studio-ui/src/ai_panel.rs`; settings rendering now lives in `crates/studio-ui/src/settings_panel.rs`. Existing AI privacy, citation, settings migration, appearance, docking, and UI tests remain in place.
- Current UI/UX work remains deferred. Preserve these maintainer-reported issues for wireframe review: source management is confusing and shows duplicate revisions; terminal needs a dockable tab and reliable shell startup; PDF needs sharper rendering and continuous scrolling; LOG files need opening support; Git needs clearer branch tracking; overall hierarchy, contrast, and text legibility need redesign.
- The wireframe and acceptance gate applies to library/document history, workspace/editor, reader/search/citations, assistant, Git/terminal, and settings/accessibility. Do not start visual redesign until the maintainer reviews those wireframes.
- Local environment inventory found ignored `data/`, `target/`, vendor/bootstrap directories, and local logs. None are tracked or staged; all untracked report artifacts are preserved outside this change.
- Final Windows workspace tests: 125 passed, 0 failed, 2 ignored; one ignored PDFium rendering test requires the PDFium runtime. Final fmt, Clippy, Debug and Release gates pass; see the PR for commands and exact results.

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
- Verified current baseline before this completion pass: branch `a2/native-knowledge-engine`, HEAD `0e4b46284cc20411ff95c3bc42348cb960685ba4`; preserved maintainer Cargo.lock/manifests, preexisting reports, and `docs/development/`.
- Added `StudioApplication::first_document_reference` for current-revision label resolution. Library selection and document search now activate Reader; code search selection opens the matching workspace file and navigates to its recorded line. A synthetic E2E assertion checks stable label, revision and SHA correspondence.
- Added persistent appearance settings for 100/125/150/175/200% UI scale, interface/editor/reader font sizes and high-contrast text, plus View zoom menu actions and keyboard shortcuts.
- PDFium renders requested pages on a worker with revision SHA256 check, 3-page texture cache, physical-page navigation, zoom/fit-width and indexed-text fallback. Synthetic PDF rendering test PASS. Runtime SHA256: `b9324fe77556753e24443b8ff1d03b39a3aa01ccd6e56e7debb82922438e8965`; runtime remains in ignored bootstrap storage; production deployment not run.
- syntect is used for bundled grammars with a 1 MiB highlight cap and current-line/line-number styling. Default grammar set omits TOML and PowerShell, which use plain-text fallback. egui_dock state serializes and round-trips after normalizing uninitialized geometry values. rfd file/folder/database/library/backup dialogs are connected.
- LSP client gained document-change/completion requests and initialization disables build scripts/proc-macros. Actual test attempted; BLOCKED/exit 1 because the rust-analyzer path is a rustup shim and reports `unknown binary`; the test exits `server output closed`. No LSP feature is claimed verified. Declared MSRV 1.96 not tested; stable 1.99.1 was available.
- **Automated verification PASS:** fmt, offline locked Clippy, workspace tests (39 passed, 0 failed, 2 ignored), Debug/Release builds and `git diff --check`; targeted synthetic PDF render PASS. The ignored LSP test was explicitly attempted and blocked as above. Production DB/library untouched. GUI interaction and deployment remain pending maintainer acceptance. No A5 work started.

## A5 Git workspace and terminal foundation — ACCEPTED WITH LIMITATIONS (maintainer-reported)
- Verified branch `a2/native-knowledge-engine`, starting HEAD `0e4b46284cc20411ff95c3bc42348cb960685ba4`, and preserved pre-existing A4-R2 changes, reports, Cargo.lock, manifests, vendor, and local configuration. No production installation, library, database, or Torven repository was changed.
- `studio-workspace::GitRepository` implements explicit clone/open, branch listing/switch/create, file status and diff, selective stage/unstage, commit, history, remote management, and explicit fetch/pull/push. A synthetic Git repository regression test covers diff, stage, unstage, branch creation, commit/history, path traversal rejection, embedded-credential rejection, and clone.
- `studio-app` exposes Git repository opening; the GUI has a Version Control pane. The pane exposes clone, branch operations, stage/unstage, commit, history, add remote, and explicit fetch/pull/push. Remote edit/removal are backend-only.
- A4-R3 stabilization adds dirty-document confirmation on main-window close, explicit UTF-8 `.log`, `.txt`, and extensionless open (including Git-ignored files), bounded 1 MiB read-only log tails, uniform syntax backgrounds, and minimal in-memory TOML/PowerShell grammars. Separate editor native windows are not implemented.
- **Terminal BLOCKED:** no PTY backend is present in `.vendor-a4-r2`; no terminal crate, shell launch, or command-runner substitute was added. Windows/Linux PTY session, ANSI, resize, clipboard and scrollback features remain unimplemented. Linux is unverified.
- `cargo +stable fmt --all -- --check`: PASS after formatting.
- `cargo +stable clippy --offline --locked --workspace --all-targets -- -D warnings`: PASS.
- `cargo +stable test --offline --locked --workspace`: PASS, 45 passed, 0 failed, 2 ignored (real rust-analyzer server and PDFium runtime tests require external runtimes).
- `cargo +stable build --offline --locked --workspace`: PASS.
- `cargo +stable build --offline --locked --workspace --release`: PASS.
- `git diff --check`: recorded in A5 test results; interactive GUI acceptance is **PENDING MAINTAINER ACCEPTANCE**.
- No commit or push was created. `.git` is read-only in this environment; the required issue number for commit trailers was also not provided. A6 has not started.

## A5-R1 PDF reader, Git tasks and PTY bootstrap — PARTIAL
- Preserved all pre-existing changes and reports. Branch remains `a2/native-knowledge-engine`, HEAD remains `0e4b46284cc20411ff95c3bc42348cb960685ba4`.
- PDFium outline access now reads actual nested document bookmarks and navigates to physical page destinations. The synthetic runtime test rendered a generated PDF page and verified bookmark hierarchy. DPI-aware sizing, page/zoom persistence, presets, fit controls and bounded cache are present. Continuous pages, progressive thumbnails, internal-link activation, text selection/copy, coordinate search highlights and in-progress renderer cancellation remain unimplemented.
- Git clone/fetch/pull/push now run in a cancellable timed background worker. Progress is indeterminate; direct-child cancellation is implemented, descendant helper cancellation is not guaranteed. Synthetic local remote operation test PASS.
- Added `studio-terminal` contracts and `docs/contracts/TERMINAL.md`; no PTY process backend is present. Reviewed candidates `portable-pty` 0.9.0 (MIT, MSRV undeclared) and `vt100` 0.18.1 (MIT, Rust 1.85). Transitive graph/license validation awaits the maintainer's offline bootstrap command: `pwsh -NoProfile -File E:\specweawe\scripts\Bootstrap-Terminal-Vendor.ps1`. The bootstrap script was parser-checked but not executed; no network/download was attempted.
- Automated verification on Windows: fmt PASS; offline locked Clippy PASS; workspace tests PASS (48 passed, 0 failed, 2 ignored); Debug/Release builds PASS; `git diff --check` PASS; targeted PDFium render/outline PASS. rust-analyzer remains BLOCKED by the installed rustup shim. Linux and interactive GUI review are NOT VERIFIED / PENDING MAINTAINER ACCEPTANCE.
- No commit or push was created. A6 has not started.

## A5-R1 terminal completion — 2026-12-16
- Maintainer completed dependency bootstrap using `.vendor-a5-r1`; existing Cargo source configuration and lockfile were preserved. `portable-pty` 0.9.0 and `vt100` 0.18.1 are integrated in `studio-terminal`.
- Implemented native multi-session PTY backend, terminal screen parsing, bounded scrollback, ANSI status-query responses, safe workspace directory handling on Windows, resize/input/close lifecycle, and bottom-panel UI integration.
- Corrected ConPTY regression: CMD rejected canonical `\\?\` local working paths, and the worker waited indefinitely for PTY reader EOF after child exit. Both are covered by passing shell-session tests.
- Windows automated gates PASS: fmt, offline locked Clippy, workspace tests (55 passed, 0 failed, 2 ignored), Debug/Release builds, and `git diff --check`. Terminal crate tests: 8 passed. Release CLI/UI smoke PASS.
- Deployment script syntax parsed. Release deployment is prepared but not applied; production install/data are unchanged. Linux and interactive maintainer GUI acceptance remain NOT VERIFIED / PENDING. Live rust-analyzer remains BLOCKED by unavailable real binary. A6 has not started.
- Detailed evidence: `A5-R1-REPORT.md` and `A5-R1-TEST-RESULTS.json`.

## A6 source acquisition and update engine — PARTIAL

- Start state: branch `a2/native-knowledge-engine`, HEAD `87dc674313d23b2719aac721e4e94ab478d4356f`. The worktree was dirty before this task; prior files were preserved. No commit/push was created.
- A5 is recorded as **ACCEPTED WITH LIMITATIONS** per maintainer instruction. Available A5-R1 test results report 55 passed/2 ignored; a historical count of 64 is not present in the available reports, while the older A5 report reports 45. The 64/55 discrepancy cannot be reconciled from retained evidence. Current A6 checkout has 67 passed/0 failed/2 ignored; that does not alter prior A5 evidence.
- Implemented native source registry metadata provenance, custom categories, revision/activity records, HTTPS conditional verification, safe manual redirects with address validation/pinning, TLS, bounded retries/timeouts/traffic/download/concurrency, staged streaming and resumable transfer, format/hash checks, quarantine, content-addressed retained revisions, incremental indexing, and in-process periodic checking.
- Periodic checks default off (interval `0`). Scheduled downloads occur only when both the interval is active and that source has explicit authorization. No automatic portal discovery or first-run bulk download.
- Added file-backed progressive ZIP parsing. Unsafe paths are rejected, symlink entries and unsupported members are skipped, no archive member is extracted, and resource-limit exhaustion returns `PARTIAL`.
- Read-only archive metadata showed AMD GPU ISA ZIP: 2,294,639 compressed bytes / 108,697,865 declared expanded bytes; NVIDIA kernel modules ZIP: 29,338,578 / 114,356,815. Their declared expansion exceeds the 64 MiB parser ceiling. No real archive content was extracted; the library/database were not reindexed.
- Windows offline gates: fmt PASS; Clippy PASS; tests 68 PASS, 0 FAIL, 2 ignored; Debug and Release build PASS. Ignored tests: PDFium runtime and live rust-analyzer binary. Synthetic loopback tests cover the acquisition pipeline. Linux/macOS, production endpoints, GUI interaction, and deployment are NOT VERIFIED / NOT RUN.
- Added `StudioApplication::context_pack` for bounded, source-attributed document/code retrieval with producer/architecture/revision filters, label, locator, page citations, and a synthetic E2E test. Remaining A6 work: verified vendor-specific connectors/discovery, missing-reference catalog, notifications, persisted configurable archive policy, full library reindex and result audit, GUI context-pack export. Cross-store JSON registry/SQLite commit is not atomic; prior revisions remain retained. A7 not started.
- Detailed evidence: `A6-DESIGN.md`, `A6-REPORT.md`, `A6-TEST-RESULTS.json`.

## A6-R1 catalog discovery and library audit — PARTIAL

- Start state confirmed on `a2/native-knowledge-engine` at `87dc674313d23b2719aac721e4e94ab478d4356f`; pre-existing dirty A6 changes were preserved. No commit/push; repository Torven untouched.
- Added configurable built-in catalogs and custom registry support for Intel, AMD, NVIDIA, AMD Radeon, UEFI Forum, USB-IF, PCI-SIG, Khronos, NVM Express, TCG, OASIS VirtIO, RISC-V, and Arm. Connectors are generic HTML anchors and JSON feeds, with URL-domain restrictions, persisted candidates and discovery reports, explicit status classification, and coverage filters. The discovery view allows selecting candidates for explicit registration; actual downloading remains in the existing source-acquisition flow.
- Native HTTPS check against the official Intel SDM catalog returned `SOURCE_UNREACHABLE` due the sandbox transport failure. No successful portal check or current revision was claimed. `scripts/Verify-OfficialCatalogs.ps1` provides one maintainer-run procedure for all enabled configured catalogs, without downloads.
- Read-only real-library audit: 76 files / 4,519,009,700 bytes; formats PDF 60, XLSX 1, ZIP 15; 76 distinct hashes, no duplicate groups, no unknown formats. Five files exceed the configured 16 MiB input ceiling. Two PDFs are not represented in the production DB index; five ZIP member-to-document mappings are not determinable from available records. No database rows are missing from disk scan and no path/hash mismatches were found. 69 indexed records lack producer and publication ID metadata.
- Staged-only reindex parsed copies of the AMD GPU ISA and NVIDIA kernel-module ZIPs into a new test database. Source/staged SHA256 matched after the indexing run (`82404f...082e2`, `3a017a...eddd`); pre-index digest evidence was not captured for that run. Both parser records are `PARTIAL`; combined staging DB has 2 archive records, 18,471 pages/chunks, 31,633,217 source bytes. Production DB/library were not promoted or modified. The reusable staging script now hashes before parsing; five archive alignment results remain unknown.
- Synthetic tests and Windows gates: 74 passed, 0 failed, 2 ignored (PDFium runtime and real rust-analyzer binary). fmt, Clippy, Debug/Release builds, and `git diff --check` PASS. Linux/macOS, interactive GUI, deployment, full production reindex, and native official-portal access are NOT VERIFIED / NOT RUN.
- Local detailed evidence: `docs/reports/A6-R1-REPORT.md` and `docs/reports/A6-R1-TEST-RESULTS.json` (ignored local outputs; do not publish). A7 has not started.

## A6-R1 limitations carried into A7
- Official-catalog transport failures from the prior task remain unresolved in this sandbox: no official portal was successfully checked or authenticated; catalog candidates and feed metadata are not proof of authenticity or currency.
- The AMD/NVIDIA large-archive staging pass was partial, not promoted; production library reindex and desktop notifications remain pending. A7 did not revisit or alter those files.
- A5 test-count discrepancy (64 reported during implementation versus 55 in the final report) remains unreconciled in the preserved historical reports.

## A7.1–A7.3 — IMPLEMENTED WITH LIMITATIONS
- Added provider-neutral `studio-ai` adapters/contracts, Ollama and OpenAI-compatible protocols, a versioned SQLite vector sidecar, exact cosine ranking, FTS5/vector fusion, bounded context, source citation validation, and an asynchronous docked AI pane.
- AI indexing starts only on explicit action. Vector cache keys include stable source reference, content SHA256, embedding model ID/version, and strategy version. Default model version is explicitly `unverified`; it is not inferred from a model name. Generation-model changes do not enter embedding keys.
- Synthetic local HTTP protocol and app-service tests pass, including semantic indexing/reuse/cancellation/resume, workspace isolation, streaming, citation validation, and a no-network remote-consent guard.
- Live local runtime check: `127.0.0.1:11434` was not listening; a real model was not available/verified. No model was downloaded and no cloud request was made.
- Context token counts use a documented UTF-8 bytes/4 heuristic. Exact SQLite cosine search is a measured baseline; benchmark process RSS was not measured. Vector payload estimate excludes SQLite/runtime overhead.
- API token handling exists as an ephemeral redacted type, but the GUI does not expose a credential-entry/store flow. Cloud-provider UI and authorized cloud calls remain unverified; local loopback operation is the default.
- Stable 1.99.1 Windows toolchain passed. Declared Rust 1.96 MSRV, Linux/macOS, production-library embedding, and interactive GUI acceptance are NOT VERIFIED. Existing PDFium/rust-analyzer ignored tests remain unchanged.
- A7.4 is implemented partially; see the A7.4 tracker entry below. No production database/library was opened or modified by these tests.

## A6-R2 — registry and discovery stabilization — PARTIAL
- Proven defect: UI settings passed the same persisted path to both `CatalogRegistry` and `OfficialSourceRegistry`; discovery serialized `CatalogData` (`catalogs`, `candidates`, `reports`) there, while source loading required `sources`. This matches the reported `missing field 'sources'` failure. A synthetic regression proves the two paths now remain separate and that migration copies catalog data without changing the prior file.
- Added versioned registry/catalog/settings schemas, validated non-destructive migration, retained backups, atomic writes, stale-writer rejection, path-specific errors, and explicit path-collision handling.
- Discovery candidate classes/provenance, canonical URL and publication-ID deduplication, scope filters, and conservative MISSING logic are implemented. Generic navigation/admin/promotional results do not become missing-document entries.
- Explicitly selected candidates can be registered, downloaded through the existing bounded acquisition flow, and incrementally indexed; no catalog-wide auto-download.
- Synthetic regression tests pass. Official portals, production registry state/repair, and real-library discovery coverage are NOT VERIFIED; no production files were opened or changed. `scripts/Repair-SourceRegistry-Separation.ps1` is dry-run by default; PowerShell 7 execution was not available in this environment.

## A7.4 — retrieval quality and technical answer contract — PARTIAL
- Added query decomposition with preservation of the original question, independent subtopic retrieval, deterministic deduplication, same-document/current-revision adjacent chunk expansion, and explicit semantic-index status.
- Strict prompt contract requires per-claim citations, language matching, separation of evidence/inference, and disclosure of insufficient or conflicting evidence. Citation display now resolves readable source details; the exact retrieved snippets can be inspected. Existing identifiers resolve to assembled context only and are NOT semantic proof that claims are supported.
- Ollama tags expose actual model digests; embedding dimension probing is user-triggered and bounded; generation transmits configured `num_ctx`. Existing unverified embeddings remain intact and are not silently treated as a verified digest.
- Conversation history is bounded in memory and scoped to workspace/library. Persistent history/resume/export, semantic entailment checks, automated contradiction detection, primary-source authority ranking, and technical source-backed quality evaluation remain NOT IMPLEMENTED or NOT VERIFIED.
- Maintainer-reported Ollama setup/inference/embedding observations are external evidence only. No real-model run or quality PASS was performed here. No model was downloaded and no production library was embedded.

## A6-R3 — document lifecycle and library management (PARTIAL)

- Confirmed and fixed the persisted catalog/source path separation, including idempotent migration when an identical catalog copy already exists. The schema-mismatch regression preserves original bytes; corrupt, mismatched, or conflicting files are reported and not silently initialized over.
- Catalog candidates now retain explicit resource kind, logical document identity, alternate URLs, exclusion state, field provenance, and revision grouping. Numeric revisions are compared numerically; non-numeric or absent revisions remain ambiguous/unknown. Generic navigation, legal, administrative, marketing, and policy links are not declared missing technical documents. Selected-catalog filtering is covered by a UI regression test.
- Source acquisition rejects excluded/quarantined or non-downloadable records before network access. HTML publication pages can be registered and checked as partial evidence; they are not treated as downloadable artifacts. 401/403 and 404 outcomes are distinct, and operation-path diagnostics distinguish missing paths, file/directory mismatch, and invalid parents. No access restriction is bypassed.
- Added lifecycle reconciliation API separating physical availability, indexing, local modification/integrity, revision update, and authenticity evidence. The API is covered with isolated synthetic database/filesystem fixtures; it was not run against production data.
- Synthetic discovery/registry/acquisition/lifecycle tests pass. Live Intel/AMD/NVIDIA/UEFI/TCG/PCI-SIG/USB-IF/NVM Express portal checks, production registry repair, selected-source registration in the maintainer UI, and end-to-end live download remain NOT VERIFIED. The maintainer's report of recovered catalog data and its digest is external evidence, not re-read here.
- Functional UI view separation and full hierarchical taxonomy remain PARTIAL: catalog selection, candidate grouping, exclusions, source details and explicit acquisition are wired, but a complete separate dashboard/missing/verification/activity/configuration workspace is not implemented. No production library/database/registry was accessed.

## A7.5 — Engineering AI Assistant (PARTIAL)

- Added ASK/ANALYZE/EDIT modes. ASK preserves read-only RAG behavior. ANALYZE adds explicitly opted-in open editor documents as separately identified working-tree evidence and keeps the original user question separate from the retrieval query. EDIT requests structured replacement proposals for eligible open UTF-8 files, previews a diff, and requires a separate user approval before hash-checked application; it does not run shell/Git operations.
- Added bounded workspace/file context services, secret-marker/name filtering in the UI path, path/hash/concurrency checks and rollback attempts for patch application, local workspace-scoped conversation persistence, rename/delete/export, and context snippet inspection.
- Automated fixtures cover bounded context, traversal/stale patch rejection, explicit patch apply, workspace conversation isolation/persistence, prompt-injection data handling, citations and existing RAG behavior. The final gate is 125 passed, 0 failed, 2 ignored; this is 19 more passed tests than the reported 106-pass prior gate, with the same two known ignored test categories. No real-model answer quality was tested in this run.
- ANALYZE currently includes selected open editor buffers only; it does not yet assemble a complete workspace snapshot, Git diff, compiler logs, test outputs, selected search results, or structured project/module map. EDIT is a constrained replacement-based patch path, not a general multi-file patch language. Conversation browsing/resumption is limited compared with a full conversation manager. Citation resolution proves identity/locator presence, not semantic entailment.
- Maintainer-reported Ollama/Radeon model observations were not re-executed. No model or cloud request was made; no production vector index was modified. Interactive acceptance, model quality, Linux/macOS, and semantic support evaluation remain NOT VERIFIED.

## Deferred backlog retained

- Dockable terminal sessions, failed-shell/channel lifecycle, workspace start directory, multiple sessions, Ctrl+C/resize and PowerShell behavior.
- Git remote branch tracking and path parsing; real rust-analyzer integration and interactive editor acceptance.
- PDF high-DPI quality, thumbnails, continuous scrolling, text selection and geometry highlights.
- Persistent desktop notifications, stronger measured RAG quality, Linux/macOS verification, broad architecture cleanup, and final UI/UX redesign.
