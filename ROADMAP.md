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
Shared native application services now back both CLI and GUI, with synthetic application E2E coverage. Maintainer visual acceptance is pending. A4 must remain unstarted until acceptance.
