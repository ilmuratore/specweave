# Roadmap

## Application boundary — current lot after PR #13
- Base: merged project/editor convergence at `22aaf6a322f33b2f4b7e5ea8681936f4425ebe6a`; this entry records the next service-boundary lot on `feature/application-service-workspace`.
- Global document/code search is now submitted through a typed `studio-app` operation. The service owns a worker and database connection, publishes queued/running/cancelling/completed/cancelled/failed states and typed completion events, and propagates cancellation into SQLite FTS queries. The UI only submits the request, polls events, and renders status/results.
- The search flow has synthetic contract and application integration tests, including cancellation, completion, worker error preservation, and unavailable database handling. No schema migration or external service is involved.
- Remaining synchronous calls are not yet declared defects without measurement: workspace/Git inspection, library/archive reads, document resolution, and some editor/reader paths still run through UI callbacks. Prioritize instrumentation and migration in this order: (1) workspace and Git snapshots, (2) bounded library/archive reads, (3) reader/document resolution, (4) AI orchestration, then (5) terminal/editor lifecycle services. Each lot should preserve existing behavior and use owned cancellation/join semantics where work can outlive a frame.
- Acceptance: global search never executes FTS on the egui frame thread; a new query cancels the previous operation and stale results cannot replace current results; cancellation stops SQLite work and its worker is joined; errors reach the UI without generic substitution; existing result ordering, limits, labels, and citations remain unchanged. Graphical interaction is still a separate maintainer check.

## Terminal PowerShell 7 acceptance
- Root cause of the false SKIP: the App Execution Alias is in a nested WindowsApps package directory and Rust `canonicalize()` returns `None` for its valid path. Shell discovery now preserves the alias path and supports `SPECWEAVE_PWSH_PATH` for deterministic testing/diagnostics.
- Verified on the maintainer host: PowerShell 7.7.1 starts under ConPTY from both the absolute alias path and automatic PATH lookup; output confirms `PS7_VERSION=7.7.1` and `PS7-PTY-OK`. The process PATH contained the package alias, so a stale app environment was not the cause in this run.
- Windows PowerShell 5.1 remains distinct and continues to reproduce `0xFFFF0000` / `System.Net.ServicePointManager`; it is not the PowerShell 7 profile. Gate results for this follow-up: 100 workspace tests passed, 0 failed, 3 ignored; fmt, Clippy, offline Debug/Release builds, and whitespace checks passed.

## Current direction after PR #12 (supersedes earlier active follow-up items)
- The web catalog discovery, candidate registration, source download/update, and scheduled acquisition product flows are removed. Official-source discovery is out of scope; the local library is maintainer-curated through a versioned manifest. Historical sections below record earlier implementation state and are not active product requirements.
- PR #12 is merged at `19444f77d7c782c639ce7625ebb0b684c82a7731`; the current project-explorer implementation is isolated on `feature/project-explorer-editor-tabs`.
- Workspace and Editor now converge on one Project destination: the explorer is persistent, open files reuse tabs by canonical absolute path, and the legacy Workspace dock ID migrates to Editor while retaining other docked panels. The project root is explicitly selected and validated; unsaved editor tabs remain open across a project switch and are not incorrectly reused for a same-named relative path.
- The manifest records stable document identity, release notes, file/revision metadata, hashes, original publication URL, license/restrictions, removed/replaced records, repository commits, and optional distribution URLs. The local validator checks path containment, file presence, revision comparison, PDF signature/parser acceptance, and exact SHA-256. A matching SHA-256 proves byte agreement with the manifest, not producer identity.
- Automated Windows checks on the PR #10 completion snapshot: 94 tests passed, 0 failed, 3 ignored; fmt, Clippy, Debug/Release offline builds, and whitespace checks passed. This historical result is superseded by the PowerShell 7 follow-up at the top of the roadmap.
- Project/editor convergence branch verification: 104 workspace tests passed, 0 failed, 3 ignored; fmt, offline locked Clippy, offline locked Debug/Release builds, and `git diff --check` passed. The PDFium, real rust-analyzer, and interactive ConPTY Ctrl+C tests remain ignored for their documented environment requirements.
- Graphical acceptance for the unified project explorer was not run in this environment. Verify project switching, tab reuse across roots, editing/saving, dirty-close confirmation, old dock-layout restoration, and continued Git/Terminal access before visual acceptance.

### Remaining screen acceptance order
1. **Project / Editor:** browse a synthetic project; open two files; reopen one and confirm tab reuse; open a same-relative-path file from another project and confirm a separate tab; save, dirty-close, restore an existing dock layout, and confirm Git and the terminal remain dockable.
2. **Terminal:** type, edit, paste, and submit commands in each installed shell; verify workspace directory, two sessions, rename, resize, close, and Ctrl+C on a foreground process. Missing `pwsh` must be explicitly reported; process startup is not `Running` until PTY initialization succeeds.
3. **Library:** validate a curated manifest against a synthetic directory; check missing/hash/revision mismatch/invalid PDF and replaced/removed release notes. Do not query catalogs or download documents.
4. **Search / Reader:** navigate a citation to the correct document/page; verify PDF and indexed-text fallback states, large-file bounds, and keyboard focus recovery.
5. **Assistant:** inspect context and citations in ASK/ANALYZE/EDIT; ensure every edit is previewed and approved and privacy/cancellation states are clear.
6. **Archives / Logs:** confirm supported, partial, protected, and unsupported states; open large and extensionless logs without unbounded reads.
7. **Git:** verify local and tracking branches, status/diff for paths with spaces and Unicode, and explicit cancellable remote operations.
8. **Settings / Home / Accessibility:** keyboard-only focus, contrast, text scaling, large controls, and empty/loading/error/recovery states at resized panel dimensions.
9. **Platforms and release:** execute Windows GUI acceptance and separate Linux/macOS builds/tests before claiming platform support; package/deployment and real-model evaluation remain separate acceptance scopes.

The six C3 wireframes remain proposals pending maintainer review. No visual acceptance is implied by implementation or build checks.

## Current status after PR #10 merge
- Base: `eb474da2c59372317f07b0a4ed7770ebcec3936d`. PR #5 delivered the C1 cleanup line; PRs #6-#8 completed logical source grouping, cancellable discovery, and the C2 lifecycle; PR #9 merged scale optimizations and six C3 wireframes; PR #10 merged the first broad navigation and UX implementation.
- The present completion/UX work keeps C2 identity, status, history, source-specific actions, and bounded pagination. Source registry parsing, local matching, summaries, and filter/sort ordering are cached between explicit state changes; the 10k synthetic filter regression protects result equivalence and stable pagination.
- Workspace navigation is now grouped and text-labeled; Terminal is a dockable tab whose sessions retain the selected workspace directory. Large controls and high-contrast selection/focus affordances are configurable. Maintainer interaction approval remains pending.
- Scheduled source monitoring waits until the configured interval elapses after application start/cancellation; per-source auto-update authorization remains required. Git status now parses NUL-delimited paths, including spaces, Unicode, tabs/newlines, and rename records.
- The configured stable Rust toolchain contains the official `rust-analyzer`; LSP startup and Windows file-URI handling were corrected and the synthetic hover/definition/diagnostics test passed when explicitly run. PDFium drawing remains conditional on its compatible local runtime. Continuous PDF scroll, selection, thumbnails, geometry highlights, and active-render cancellation remain open.
- The maintainer's comparison build/test output was not supplied, so this checkout's baseline is recorded independently. Linux/macOS, visual acceptance, live portals, production library, real-model RAG quality, and packaging are not verified in this work.

## Current follow-up: terminal, discovery, workspace/editor, shortcuts
- The reported Windows PowerShell failure is reproducible in the app's ConPTY: Windows PowerShell exits with `0xFFFF0000` and reports `System.Net.ServicePointManager` before a PTY-start event. `-NoProfile` and removing `TERM`/`COLORTERM` did not fix it. The UI now labels startup as pending, surfaces the diagnostic, and keeps `cmd.exe` available. PowerShell acceptance is NOT PASS until input works in the maintainer's environment.
- `pwsh`, Windows PowerShell, and `cmd.exe` are listed distinctly; terminal session rename, independent sessions, workspace working directory, resize, close, and closed-channel diagnostics have automated coverage. Ctrl+C via ConPTY ETX did not interrupt a foreground `ping` on this host; its Windows interactive test is ignored and acceptance remains OPEN.
- Discovery now preserves panic payloads in task errors and classifies HTTP 403 as restricted access without retry/bypass. Default AMD, NVIDIA, and Radeon GPUOpen catalog entries were corrected to specific official documentation indexes. Other live catalogs were not tested.
- The workspace pane exposes open editor files and reuses an existing tab when a file is opened again. Ctrl+F focuses/runs global search except when editor text has focus, where editor Find takes precedence. These changes do not replace the dock layout or remove existing workspace/editor functions.

## Next UI/UX lots and acceptance
1. Workspace/editor convergence: tree opens a single reusable tab per file; dirty state and save/close prompts persist; old dock layout IDs restore; terminal remains dockable. Verify with a saved pre-change layout and multiple files.
2. Terminal hardening: PowerShell 7/Windows PowerShell/cmd selection reports actual process state; command input, workspace directory, two sessions, rename, resize, Ctrl+C, close and startup/exit errors are manually verified on Windows.
3. Search/reader: result and citation identity navigate to the correct document/page; PDF and text fallback state are explicit; large files remain bounded; keyboard focus returns correctly.
4. Library: one row per logical document; category/producer/status filters, history and ambiguous revisions preserve C2 results on large synthetic data.
5. Official sources: selected-source checks show per-item progress/errors; 401/403 remain restricted; only eligible direct artifacts can be acquired after explicit selection.
6. Assistant: ASK/ANALYZE/EDIT disclose context and evidence; citations expose supporting snippets; edits require preview and approval; privacy and cancellation paths are tested.
7. Archives and logs: supported/partial/unsupported/protected formats have distinct messages; large and extensionless logs open with bounded reads.
8. Git: local/upstream tracking is clear; paths with spaces and Unicode parse correctly; remote actions are explicit, cancellable, and report failures.
9. Settings/accessibility and Home: keyboard-only navigation, focus visibility, theme/contrast/scaling/large controls, empty/loading/error/recovery states pass maintainer review at resized panel dimensions.
10. Cross-platform and release: Linux/macOS builds and tests, packaging, live portal access, and real-model quality require separate executed acceptance; no such platform or external service is implied verified here.

The sequence above is functional and testable; global visual restyling remains dependent on maintainer review of the C3 wireframes and subsequent interactive acceptance.

## C2 document/source lifecycle — merged; scale checked
- PR #6 added logical source grouping and revision history; PR #7 moved catalog discovery behind a cancellable application task; PR #8 completed source lifecycle actions and persistence compatibility.
- Synthetic Release measurements exposed quadratic scans in source/revision grouping and local document matching. Shared indexes reduced 50k-document runs from 19.073 s / 134.540 s to 0.256 s / 0.073 s respectively. The reproducible dataset, command, full 10k/50k results, and environment limits are recorded in `docs/development/active/C2-C3-WIREFRAMES.md`.
- The library view now computes source matches once per group set and reuses them for document summaries and visible detail rows. Identity/hash matching semantics, revision history, ambiguous ordering, and per-source selection remain covered by regressions.
- A repeat Release run on this branch with 10k/50k logical documents (12k/60k source and revision records) measured grouping at 40/245 ms and indexed matching at 10/74 ms. Reproduction command and dataset generator are documented in `TRACKER.md` and `docs/development/active/C2-C3-WIREFRAMES.md`; timings are host-specific.
- Interactive acceptance is still pending. No production library, registry, database, or portal was used in scale tests.

## C3 — wireframes ready for maintainer review
- Six static low-fidelity proposals cover workspace/editor, logical-document library, search/reader, assistant modes, official sources, and settings/accessibility. See `docs/development/active/C3-WIREFRAMES.html` and the accompanying acceptance notes in `docs/development/active/C2-C3-WIREFRAMES.md`.
- Maintainer review is required before visual implementation. Focus order, 44 px controls, contrast, independent scaling, explicit error recovery, and `Verified` / `Unknown` / `Ambiguous` labels are included in the proposal.

## 0.1.0-alpha foundation
- Rust workspace, local-first CLI, schema-versioned SQLite/FTS5 access, backup and integrity primitives.
- Recursive inventory with streaming SHA256, incremental cache, stable content revisions, limits, progress, cancellation, and checkpoint recovery.
- Bounded document parser interface and native desktop shell.

## A2: native knowledge engine — PARTIAL
- Implemented parser adapters for PDF text, UTF-8 text/source, JSON, XML, static HTML, CSV, workbook formats, and bounded ZIP text/code members.
- Implemented clean database initialization and real-library indexing path; full real-library outcome is recorded in the local A2 report.
- Remaining: all-or-nothing library transaction/tombstones, richer metadata extraction, robust resource policy configuration, full archive/repository analysis, broader source symbol indexing, official-source verification and update discovery.
- OCR, protected-document password acquisition, graphical PDF rendering, and unsupported binary/member extraction remain unsupported or partial.

## A3: native desktop — PARTIAL
- Implemented an eframe/egui and egui_dock desktop shell with real database inventory/search/label navigation, settings, Git workspace status, and cancellable background indexing.
- GUI build and startup smoke are recorded locally. PDF graphical rendering, editor/source symbol navigation, richer archive browsing, and interactive usability/accessibility review remain incomplete.

## A6: official sources and updates — PARTIAL
- Implemented the Rust source registry, metadata provenance, revision/activity history, conditional HTTPS checks, bounded staged acquisition, integrity/format validation, quarantine, explicit incremental indexing, and optional in-process periodic checks.
- A scheduled download requires explicit per-source authorization. Authenticity and technical currency remain UNVERIFIED unless supported by source evidence; matching HTTP validators establish only endpoint state.
- ZIP member indexing is file-backed, bounded and progressive; limit exhaustion is reported as PARTIAL.
- Implemented application API: bounded context-pack candidates with persistent labels and citations. GUI export is not yet available.
- Not implemented: vendor portal discovery/connectors, a catalog of missing documents, desktop notifications, configurable archive safety ceilings, and full production-library reindex. A7 AI work is not started.

## Later
- Extension interfaces, semantic search, AI integrations, and MCP are not implemented.
- Cross-platform builds must be independently tested before claiming portability. Every feature remains incomplete until exercised by its acceptance checks.

### A3-R1
Shared native application services now back both CLI and GUI, with synthetic application E2E coverage. A3-R1 is accepted within the maintainer-verified scope; retained limitations are listed in the tracker.

## A4: native code editor and workspace — PARTIAL
- Implemented safe lazy workspace browsing, Git status display, code indexing/search namespace, source references with line ranges and workspace identity, multi-file UTF-8 editing, line number and lightweight syntax coloring, find/replace, go-to-line, explicit save, external-change protection, unsaved close prompts, reopenable dock panes and persisted open-pane order.
- Added local official-source registry and integrity-checked local staging groundwork. No remote verification/download, automated discovery, activation, scheduled checks, or notifications are implemented.
- A4-R2 adds PDFium rendering, native dialogs, syntect highlighting, and serialized egui_dock state. Real rust-analyzer integration remains blocked by the missing toolchain executable; TOML and PowerShell syntax grammars are absent from this syntect bundle; interactive acceptance is pending.

## Historical A6 groundwork
- This section describes the earlier A4 baseline. The current A6 status and implementation scope are recorded below.

## A6-R1 — catalog discovery and library audit (partial)

- Configurable generic HTML and JSON-feed connectors, persistent candidate/discovery records, status classification, filtered coverage reports, and explicit source registration are implemented.
- The real-library audit and isolated archive reindex workflows are available through the CLI/PowerShell scripts. No production promotion is automatic.
- Vendor-specific semantic adapters, complete official coverage, persistent desktop notifications, bulk candidate download from the discovery view, successful native portal checks, and complete archive attribution remain incomplete or unverified. A7 is not started.

### A4-R1 IDE layout and editor corrections — implemented; maintainer graphical review pending
- Added traditional File/Edit/View/Project/Windows/Help menus, compact navigation, persistent lazy project tree, manual refresh, and editor-only default dock layout.
- Mixed newline files can be viewed without altering the source and converted only after explicit LF/CRLF selection. LF, CRLF, CR, BOM, empty, and missing-final-newline behavior is covered by synthetic tests.
- Do not begin A5 until the maintainer has visually verified navigation, file opening, and menus.

### A4-R2 consolidation and accessibility
- Library and document Search selection now share a current-revision label/reference route to the Reader; code search opens the editor at the indexed line.
- Configurable UI scale, interface/editor/reader font sizes, contrast setting and zoom actions are implemented.
- PDFium worker renders a requested page after SHA256 verification and retains a bounded cache; indexed text remains available. Dock state and native file dialogs are implemented.
- Latest automated checks: fmt, offline Clippy, workspace tests, Debug/Release builds and synthetic PDF rendering PASS. Live LSP is BLOCKED by the rustup shim; TOML/PowerShell highlighting is PARTIAL; maintainer interactive acceptance remains pending.
- PDFium page rendering, bundled syntect grammars, serialized dock state, and native dialogs are implemented locally. Remaining limitations: no geometry-based PDF match highlight, plain-text fallback for TOML/PowerShell, and real rust-analyzer binary unavailable. Reader text fallback remains available.
- Do not begin A5 before the maintainer completes interactive acceptance of document navigation and appearance controls.

## A5: Git workspace and terminal foundation — ACCEPTED WITH LIMITATIONS
- `studio-workspace` provides explicit local Git operations: clone/open, branch listing and switching/creation, status, diff, selective stage/unstage, commit, history, remotes, and user-triggered fetch/pull/push. The GUI has a Version Control pane; remote URL add is exposed, while editing/removing remotes remains API-only.
- A4-R3 stabilization adds dirty-document confirmation on main-window close, explicit opening for `.log`, `.txt`, and extensionless UTF-8 files, bounded read-only tails for large logs, and uniform editor backgrounds. Small TOML and PowerShell grammars supplement the bundled syntect grammars.
- Native integrated PTY terminal is implemented after maintainer dependency bootstrap. Windows automated tests pass; Linux remains unverified. Editor auxiliary windows remain unimplemented.
- A5-R1 moves clone/fetch/pull/push into a cancellable, timed worker. UI progress is indeterminate; direct Git-child cancellation is implemented, but descendant credential-helper cancellation is not guaranteed.
- PDFium now reads native bookmark outlines and follows physical page destinations. The synthetic runtime test passed. Rendering accounts for zoom/DPI, with bounded output and texture cache; thumbnails, continuous mode, internal links, selectable text, geometry search highlights, and active-render cancellation remain unimplemented.
- The maintainer accepted A5 with limitations. Windows offline gates passed at 55 tests, 2 runtime tests ignored; a separate historical count of 64 could not be reconciled from retained reports. Real rust-analyzer remains unavailable, Linux is unverified, and interactive GUI details remain subject to the maintainer's stated acceptance scope.

## A7.1–A7.3 — implemented with limits

- Provider-independent local AI contracts, Ollama and OpenAI-compatible adapters, model listing, batch embeddings, streaming generation, and cancellable semantic indexing are implemented.
- SQLite exact-cosine vector storage is a separate sidecar with schema versioning, identity/dimension checks, stable labels, model/version/strategy keys, and retained inactive historical records.
- FTS5 and vector results are fused with workspace and metadata filters; RAG packs reserve a heuristic context/output budget and validate or remove unknown citation markers.
- A minimal docked AI pane supports provider configuration, explicit embedding indexing, questions, streamed answers, cancellation, and source navigation.
- A7.4 and A7.5 are partial; see the current tracker entries. A8, automatic model installation, cloud credential UI, approximate vector indexes, and MCP are not started.

## A6-R2 — stabilization (implemented with external checks pending)

- Separated the source registry from catalog/discovery persistence, added versioned non-destructive migration, atomic writes with retained backups, collision checks, and stale-writer rejection.
- Discovery now classifies and deduplicates candidates and only reports MISSING for sufficiently identified, in-scope technical publications. Explicit selection is required before batch acquisition/indexing.
- Real official-portal coverage, production registry repair, and real-library audit remain pending maintainer execution.

## A7.4 — retrieval and strict technical RAG (partial)

- Added bounded subtopic retrieval, same-revision adjacent context, model digest/context-window observability, context inspection, readable navigable citations, and a stricter answer contract.
- Identifier-valid citations do not establish semantic support. No verified source-backed technical evaluation set or real-model quality run was completed in this environment. Multi-turn history is bounded in memory only; persistence/export and semantic entailment checks remain open.

## A6-R3 — PARTIAL
- Added source resource-kind and logical-revision grouping, explicit exclusion/quarantine handling, safer artifact selection, path diagnostics, acquisition-state distinction, and local file/database/catalog/source reconciliation API.
- Remaining: verify actual vendor portals and selected registration on the maintainer machine; implement full separated source-management views and taxonomy filters; exercise complete reconciliation against an isolated copy of the real library; improve revision comparison for non-numeric versions without inventing order.

## A7.5 — PARTIAL
- Added ASK/ANALYZE/EDIT mode controls, bounded opt-in open-file context, workspace-scoped persisted conversations and Markdown export, context inspection, and explicit hash-checked patch preview/application.
- Remaining: structured workspace/module/diff/test/log context, richer conversation list/resume, semantic citation support evaluation, real Ollama quality run, and interactive maintainer acceptance. No A8 work started.
