# Architecture

## Application boundary — current implementation

`studio-app` is the in-process application-service layer and has no dependency on `studio-ui`, egui, or rendering types. For global full-text search, the UI submits a `SearchRequest` and owns a `SearchOperation` handle. The operation emits typed start/finish events, exposes queued/running/cancelling/terminal status, reports typed failures, and accepts cancellation. Its worker opens its own application/database connection, performs bounded document and code FTS queries, and joins on completion or handle drop. SQLite query cancellation is driven by the shared cancellation token; no database handle crosses the UI thread boundary.

`studio-ui` now consumes that contract for the global toolbar and Search pane and polls it from the frame loop; it no longer calls synchronous `StudioApplication::search_all` for those views. This removes query execution from the rendering thread, but does not claim a measured reduction in query compute time or eliminate all synchronous work. Workspace/Git inspection, library and archive reads, document resolution, and several editor/reader calls remain synchronous UI-to-application calls. The UI also still has direct crate-level integrations for AI, editor, terminal, and workspace behavior. These are candidates for later, individually tested service boundaries rather than part of this extraction.

The contract currently covers one concrete operation, not a general RPC layer: request and response types, typed operation errors, lifecycle status, cancellation, and start/finish notifications. FTS does not expose meaningful percentage progress, so this operation reports lifecycle states instead of a fabricated percentage. The schema and persisted data formats are unchanged.

SpecWeave separates shared contracts (`studio-core`), persistence (`studio-database`), query behavior (`studio-search`), local repository inspection (`studio-workspace`), scanning and parsers (`studio-indexer`), CLI orchestration (`studio-cli`), and the native desktop shell (`studio-ui`). Core crates do not depend on a specific operating system or project.

`studio-database` uses `rusqlite` with bundled SQLite, FTS5, and backup support. Writes to each indexed document are transactional; an entire library scan is not one transaction. SQLite WAL behavior uses SQLite defaults and is not yet stress-tested under concurrent UI and CLI writers. The UI opens its connected database read-only and indexing runs in a worker.

The scanner records paths relative to a caller-selected library root and binds revisions to SHA256. A cache preserves IDs through uniquely recognized moves; labels are based on document/revision identity and page/chunk ordinal. Aliases remain database records. Paths are not used as permanent source identity.

Parsers report parser/version/state and notes. Implemented adapters cover UTF-8 text and source, JSON, XML, static HTML, CSV, workbook formats through calamine, text/code members of bounded ZIPs, and PDF page text through lopdf. The parser contract does not establish authenticity, publisher identity, license permission, or current revision. PDFs that need OCR, graphical PDF rendering, precise geometry, or printed page numbering are not fully supported. ZIP nesting is not recursively unpacked; binary and complex members may be skipped. Unsupported and limit-exceeded records are explicit.

The Rust desktop application uses eframe/egui with egui_dock. It provides dashboard, library, FTS search, document reader, archive status, Git workspace status, indexing tasks, and settings. The PDF reader renders selected pages with PDFium, reads native bookmark outlines, verifies the source hash, and bounds render dimensions and texture caching. It does not yet provide continuous scrolling, progressive thumbnails, internal-link activation, text selection, geometry search highlighting, or cancellation within an active PDFium render. There is no symbol browser, automatic official-source discovery, or update monitor.

Windows is the only platform built and exercised in this task. Linux and macOS support remain unverified. Local dependencies are pinned in `Cargo.lock`; local vendor/configuration data is excluded from Git. User libraries, databases, caches, and reports are not repository content.

## A3-R1 deep refactor

CLI and GUI now share `studio-app` application services. `StudioApplication` is the runtime boundary for native database connection, statistics, documents, search, labels, revisions, archives, source path resolution, verification, workspace inspection, backup/restore, and library indexing. GUI and CLI do not issue SQL directly. `studio-database` owns the native Studio schema and low-level SQLite access; the legacy schema is reachable only through the explicit migration command/API.

Library indexing uses one typed operation report and progress contract in `studio-indexer`, called through `studio-app` by both frontends. The GUI clears document/search state on database reconnection, cancels an active index operation on database switch, and resets progress on terminal completion. End-to-end service tests use synthetic databases and exercise the same API as the GUI. Interactive visual acceptance remains with the maintainer.

## A4 native editor and workspace

`studio-editor` owns bounded UTF-8 file loading, safe workspace traversal, document editing, line ending/BOM preservation, conflict-aware saving, and the optional LSP protocol client. `studio-app` exposes workspace exploration, file opening, workspace indexing, Git identity, and source registry operations. The egui frontend consumes these APIs and does not issue SQL. Source-code search hits carry their workspace/library identity; the UI refuses to open a code hit when it belongs to a different active workspace.

The editor uses multiple file tabs, line numbers, syntect syntax highlighting from bundled grammars plus small in-memory TOML and PowerShell definitions, find/replace, line navigation, Ctrl+S, dirty-state prompts, and external-change checks. Highlighting is capped at 1 MiB; larger files use plain text. Functional dock state is serialized with egui_dock/serde; uninitialized geometry values are normalized before persistence. PDFium renders requested pages on a worker thread with SHA256 verification and a bounded two-page UI texture cache. rust-analyzer client protocol additions exist, but real server integration remains blocked because the installed command is only a rustup shim without the toolchain binary.

Git operations live in `studio-workspace::GitRepository`, are invoked through the configured Git executable without shell interpolation, and are exposed to the UI through a dedicated Version Control pane. Cloning and remote synchronization require explicit user actions. HTTP userinfo is rejected on new remote URLs and redacted when remote URLs are displayed. Clone/fetch/pull/push run in a cancellable timed background task; cancellation only guarantees termination of the direct Git child. `studio-terminal` uses the vendored PTY backend for explicit user-created native shell sessions; Windows tests pass and Linux remains unverified.

### A5-R1 reader and terminal contracts

`studio-ui::pdf_reader` uses a worker for PDFium rendering and native outline access. Render width accounts for physical pixel density and zoom and is capped by pixel and texture limits. Last page and zoom are persisted. Native outline entries come from PDFium bookmarks only; no outline is synthesized when a source has none. The PDF viewer is currently a single-page view with indexed-text fallback.

`studio-terminal` owns PTY sessions, terminal screen parsing, bounded scrollback, input, resize, and shell lifecycle. No command runner substitutes for a PTY. The project still does not launch commands automatically.

## Official-source groundwork

`studio-app` owns the local official-source registry, provenance records, revision history, activity log, category extensions, HTTPS acquisition, conditional verification, safe redirect handling, streaming downloads, staging, digest/format/size checks, quarantine, and explicit indexing. New revision bytes are retained under content-addressed paths; the prior revision is retained and its database revision remains addressable. Integrity and HTTPS reachability do not establish publisher authenticity or technical validity. Optional in-process periodic checks are disabled at interval `0`; scheduled downloads require per-source authorization. The service uses no external portal discovery and does not claim that a source is current without comparable validators or a newly acquired revision.

ZIP indexing supports bounded partial extraction. File-backed ZIP parsing reads the central directory and then streams selected members under limits on archive input size, entry count, member size, compression ratio, and cumulative expanded bytes. Limit exhaustion is reported as `PARTIAL`. The source and project indexer continue to use separate indexing operations; archive members are represented as locators inside the archive rather than extracted as filesystem paths.

`StudioApplication::context_pack` exposes bounded source-attributed search candidates across document and code namespaces with producer, architecture, and revision filters. Each result carries its stable label, metadata (including SHA256 when available), locator, page references, excerpt, and source type. The API is local and does not invoke an AI service; GUI export is not implemented.

A6-R1 adds `studio-app::catalog` for configurable catalog definitions, HTML-anchor and JSON-feed discovery, candidate-to-local comparison, persistent discovery reports, producer/category/family/workspace coverage queries, and generic custom catalogs. Catalog redirects must remain within the configured domains. Generic HTML links do not attest revision identity; only explicit feed fields can supply source-reported document ID/revision/date. The UI registers selected candidates as unverified sources for the existing explicit acquisition workflow. Discovery does not download automatically. The application service also exposes a read-only library audit, and the CLI can index selected archives into an isolated database for comparison. Official endpoint connectivity is not claimed where native HTTPS is blocked.

## A4-R1 IDE shell and text-file round trip

The native UI is organized into `menu_bar` and `workspace_tree` modules. A traditional menu dispatches typed actions; database connection and initialization remain in Settings. Compact navigation opens dock panes. The project explorer is persistent and resizable, loads children on expansion, preserves selection and expanded paths, and refreshes explicitly. The initial/reset dock layout opens the editor only.

`EditorDocument` accepts valid UTF-8 with LF, CRLF, CR, no terminators, and UTF-8 BOM. Homogeneous endings are retained on save. Mixed-ending files open as a normalized view but remain read-only; a no-op save does not write. Editing requires explicit user conversion to LF or CRLF.

## A4-R2 document navigation and accessibility

`StudioApplication::first_document_reference` resolves a document ID to the first label and locator on its current indexed revision. The Library and document Search views route that typed result to the same Reader pane; code search continues to route to the workspace editor and source line. The API returns no reference when a current revision has no indexed chunk, which the UI reports explicitly.

User settings now persist interface scale, interface text size, editor and reader sizes, and high-contrast text. View zoom actions adjust and save the interface scale. The PDF reader remains text/reference-only until a graphical renderer and its runtime are selected and packaged. Bootstrap requirements and verified candidates are recorded in the A4-R2 report. No database or production files were changed.

## A7.1–A7.3 AI services

`studio-ai` defines provider-neutral embedding and generation traits, local Ollama/OpenAI-compatible HTTP adapters, token-budget contracts, deterministic hybrid ranking, citation checks, and a versioned SQLite vector sidecar. `studio-database` remains the owner of the document database; vectors can be rebuilt separately. `studio-app` exposes shared semantic indexing and RAG services for the GUI and CLI, and `studio-ui` calls these services on cancellable workers without SQL. Model installation and whole-library embedding do not run automatically.

## A6-R2 source catalogs and registry persistence

The source registry and discovery catalog are separate persisted stores. User settings retain their own schema version; both JSON stores validate their root schema, migrate supported older versions without dropping reports, use retained backups and atomic replacement, and reject concurrent stale writers. Discovery candidates carry an explicit classification and field-level provenance. Generic navigation and administrative pages are not treated as missing technical publications. Explicitly selected candidates may enter the existing bounded acquisition and indexing workflow; discovery never triggers bulk downloads.

## A7.4 retrieval and answer presentation

The application keeps the original user question and performs bounded subtopic searches, expands selected same-revision adjacent chunks, deduplicates results and accounts for prompt material in its context estimate. The strict prompt asks the model to cite individual claims, label inference and insufficiency, and identify conflicts. Displayed citation labels resolve to source metadata and exact retrieved snippets are inspectable. Current validation proves citation identifiers resolve to items in the assembled context only; it does not prove that a passage entails a claim or that the technical answer is correct. A7.5 adds an opt-in local conversation store and ASK/ANALYZE/EDIT interaction. ANALYZE currently includes selected open editor buffers only. EDIT applies only an explicitly approved, hash-checked replacement plan and does not execute commands or Git operations.

## A6-R3 document lifecycle

Discovery candidates preserve source evidence, logical document identity, alternate URLs, explicit exclusions, and resource kinds. Logical-document views group known revisions without removing physical revision records; numeric revision comparison does not imply semantic equivalence. The lifecycle reconciliation API reports physical availability, indexing, local integrity/change, update evidence, and authenticity as separate dimensions. It is an API over a caller-selected root and database; this lot did not run it against production data. Vendor portal checks and a fully separated source-management workspace remain unverified or incomplete.

## A7.5 engineering assistant

`studio-ai` owns bounded context contracts, conversation persistence, and validated patch plans. `studio-ui` passes only user-opted-in editor content to ANALYZE/EDIT; retrieved document and code excerpts remain untrusted data. EDIT produces a preview and requires a distinct user approval. Target paths must remain inside the selected workspace, be regular UTF-8 files, and match the content hash captured for the plan. A concurrent change aborts application; failed multi-file writes trigger restoration attempts and report rollback failure explicitly. This is not a general autonomous agent and has no terminal, network, or Git mutation tool access.
