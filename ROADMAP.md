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
- Remaining: real rust-analyzer integration (component unavailable), full docking geometry persistence, interactive editor acceptance by the maintainer, advanced syntax support, and full remote source acquisition pipeline.

## A6 groundwork (partial; not started as a full phase)
- Persistent source metadata and explicit unsupported network status are available through `studio-app`.
- Source authenticity, current revision, licensing, safe HTTPS download, activation/revision history, reindex orchestration, periodic monitoring, and maintainer notifications remain unimplemented.
