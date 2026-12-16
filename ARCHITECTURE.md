# Architecture

SpecWeave separates shared contracts (`studio-core`), persistence (`studio-database`), query behavior (`studio-search`), local repository inspection (`studio-workspace`), scanning and parsers (`studio-indexer`), CLI orchestration (`studio-cli`), and the native desktop shell (`studio-ui`). Core crates do not depend on a specific operating system or project.

`studio-database` uses `rusqlite` with bundled SQLite, FTS5, and backup support. Writes to each indexed document are transactional; an entire library scan is not one transaction. SQLite WAL behavior uses SQLite defaults and is not yet stress-tested under concurrent UI and CLI writers. The UI opens its connected database read-only and indexing runs in a worker.

The scanner records paths relative to a caller-selected library root and binds revisions to SHA256. A cache preserves IDs through uniquely recognized moves; labels are based on document/revision identity and page/chunk ordinal. Aliases remain database records. Paths are not used as permanent source identity.

Parsers report parser/version/state and notes. Implemented adapters cover UTF-8 text and source, JSON, XML, static HTML, CSV, workbook formats through calamine, text/code members of bounded ZIPs, and PDF page text through lopdf. The parser contract does not establish authenticity, publisher identity, license permission, or current revision. PDFs that need OCR, graphical PDF rendering, precise geometry, or printed page numbering are not fully supported. ZIP nesting is not recursively unpacked; binary and complex members may be skipped. Unsupported and limit-exceeded records are explicit.

The Rust desktop application uses eframe/egui with egui_dock. It provides dashboard, library, FTS search, text/reference reader, archive status, Git workspace status, indexing tasks, and settings. The reader does not yet render PDF pages as graphics. There is no symbol browser, automatic official-source discovery, or update monitor.

Windows is the only platform built and exercised in this task. Linux and macOS support remain unverified. Local dependencies are pinned in `Cargo.lock`; local vendor/configuration data is excluded from Git. User libraries, databases, caches, and reports are not repository content.

## A3-R1 deep refactor

CLI and GUI now share `studio-app` application services. `StudioApplication` is the runtime boundary for native database connection, statistics, documents, search, labels, revisions, archives, source path resolution, verification, workspace inspection, backup/restore, and library indexing. GUI and CLI do not issue SQL directly. `studio-database` owns the native Studio schema and low-level SQLite access; the legacy schema is reachable only through the explicit migration command/API.

Library indexing uses one typed operation report and progress contract in `studio-indexer`, called through `studio-app` by both frontends. The GUI clears document/search state on database reconnection, cancels an active index operation on database switch, and resets progress on terminal completion. End-to-end service tests use synthetic databases and exercise the same API as the GUI. Interactive visual acceptance remains with the maintainer.

## A4 native editor and workspace

`studio-editor` owns bounded UTF-8 file loading, safe workspace traversal, document editing, line ending/BOM preservation, conflict-aware saving, and the optional LSP protocol client. `studio-app` exposes workspace exploration, file opening, workspace indexing, Git identity, and source registry operations. The egui frontend consumes these APIs and does not issue SQL. Source-code search hits carry their workspace/library identity; the UI refuses to open a code hit when it belongs to a different active workspace.

The editor uses multiple file tabs, line numbers, monospace presentation, lightweight built-in syntax coloring, find/replace, line navigation, Ctrl+S, dirty-state prompts, and external-change checks. Functional dock panes can be closed, reopened from navigation, de-duplicated, reordered, and reset. The persisted layout currently stores open functional pane IDs and order; split geometry and sizes are not persisted because the required docking serialization dependency is unavailable in the local vendor set. LSP framing and lifecycle code are implemented, but real rust-analyzer diagnostics/hover/definition remain unverified because the installed command is only a rustup shim without the component.

## Official-source groundwork

`studio-app` owns a local, persistent official-source registry with library/workspace scopes, provenance and verification state fields, HTTPS URL validation, and local candidate staging with format/size/hash checks. Hash/integrity results do not assert publisher authenticity or technical validity. Network checks, remote downloads, redirect/TLS policy enforcement, automatic indexing/activation, scheduled monitoring, and notifications are not implemented; source checks return an explicit unsupported result. These are future acquisition-service work, not completed A6 functionality.

## A4-R1 IDE shell and text-file round trip

The native UI is organized into `menu_bar` and `workspace_tree` modules. A traditional menu dispatches typed actions; database connection and initialization remain in Settings. Compact navigation opens dock panes. The project explorer is persistent and resizable, loads children on expansion, preserves selection and expanded paths, and refreshes explicitly. The initial/reset dock layout opens the editor only.

`EditorDocument` accepts valid UTF-8 with LF, CRLF, CR, no terminators, and UTF-8 BOM. Homogeneous endings are retained on save. Mixed-ending files open as a normalized view but remain read-only; a no-op save does not write. Editing requires explicit user conversion to LF or CRLF.

## A4-R2 document navigation and accessibility

`StudioApplication::first_document_reference` resolves a document ID to the first label and locator on its current indexed revision. The Library and document Search views route that typed result to the same Reader pane; code search continues to route to the workspace editor and source line. The API returns no reference when a current revision has no indexed chunk, which the UI reports explicitly.

User settings now persist interface scale, interface text size, editor and reader sizes, and high-contrast text. View zoom actions adjust and save the interface scale. The PDF reader remains text/reference-only until a graphical renderer and its runtime are selected and packaged. Bootstrap requirements and verified candidates are recorded in the A4-R2 report. No database or production files were changed.
