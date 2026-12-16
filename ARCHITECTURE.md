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
