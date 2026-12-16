# Roadmap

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

## Later
- Official source discovery and update monitoring, extension interfaces, semantic search, AI integrations, and MCP are not implemented.
- Cross-platform builds must be independently tested before claiming portability. Every feature remains incomplete until exercised by its acceptance checks.

### A3-R1
Shared native application services now back both CLI and GUI, with synthetic application E2E coverage. A3-R1 is accepted within the maintainer-verified scope; retained limitations are listed in the tracker.

## A4: native code editor and workspace — PARTIAL
- Implemented safe lazy workspace browsing, Git status display, code indexing/search namespace, source references with line ranges and workspace identity, multi-file UTF-8 editing, line number and lightweight syntax coloring, find/replace, go-to-line, explicit save, external-change protection, unsaved close prompts, reopenable dock panes and persisted open-pane order.
- Added local official-source registry and integrity-checked local staging groundwork. No remote verification/download, automated discovery, activation, scheduled checks, or notifications are implemented.
- A4-R2 adds PDFium rendering, native dialogs, syntect highlighting, and serialized egui_dock state. Real rust-analyzer integration remains blocked by the missing toolchain executable; TOML and PowerShell syntax grammars are absent from this syntect bundle; interactive acceptance is pending.

## A6 groundwork (partial; not started as a full phase)
- Persistent source metadata and explicit unsupported network status are available through `studio-app`.
- Source authenticity, current revision, licensing, safe HTTPS download, activation/revision history, reindex orchestration, periodic monitoring, and maintainer notifications remain unimplemented.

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

## A5: Git workspace and terminal foundation — PARTIAL
- `studio-workspace` provides explicit local Git operations: clone/open, branch listing and switching/creation, status, diff, selective stage/unstage, commit, history, remotes, and user-triggered fetch/pull/push. The GUI has a Version Control pane; remote URL add is exposed, while editing/removing remotes remains API-only.
- A4-R3 stabilization adds dirty-document confirmation on main-window close, explicit opening for `.log`, `.txt`, and extensionless UTF-8 files, bounded read-only tails for large logs, and uniform editor backgrounds. Small TOML and PowerShell grammars supplement the bundled syntect grammars.
- Integrated terminal is BLOCKED pending maintainer execution of `scripts/Bootstrap-Terminal-Vendor.ps1`; no command-runner substitute is used. Editor auxiliary windows are not implemented, and interactive maintainer acceptance remains pending.
- A5-R1 moves clone/fetch/pull/push into a cancellable, timed worker. UI progress is indeterminate; direct Git-child cancellation is implemented, but descendant credential-helper cancellation is not guaranteed.
- PDFium now reads native bookmark outlines and follows physical page destinations. The synthetic runtime test passed. Rendering accounts for zoom/DPI, with bounded output and texture cache; thumbnails, continuous mode, internal links, selectable text, geometry search highlights, and active-render cancellation remain unimplemented.
- Windows offline locked fmt, Clippy, workspace tests, Debug/Release builds, `git diff --check`, and the targeted PDFium test pass on the current checkout. Two runtime-dependent tests remain ignored by default; real rust-analyzer is blocked by a rustup shim. Linux and interactive GUI review are unverified. A6 has not started.
