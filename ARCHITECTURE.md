# Architecture

SpecWeave Studio follows a **core → contract (`studio-app`) → frontend (`studio-cli` / `studio-ui`)** layering. Core crates do not depend on a specific operating system, project, or UI framework.

## Workspace crates

- `studio-core`: shared domain types, identifiers, cancellation tokens, errors, metadata, and search hit contracts.
- `studio-database`: native SQLite persistence (`rusqlite` bundled with FTS5 and backup support), schema versioning, and cancellable FTS queries.
- `studio-search`: FTS query construction and search execution over `studio-database`.
- `studio-indexer`: recursive SHA-256 scanner, incremental cache, and bounded parser adapters (`lopdf`, `calamine`, `zip`, `quick-xml`, `scraper`, UTF-8 text/code).
- `studio-workspace`: local Git inspection and explicit Git repository operations (`GitRepository`, cancellable `GitRemoteTask`).
- `studio-editor`: safe lazy workspace traversal, bounded UTF-8 document model with LF/CRLF/CR/BOM preservation, conflict-aware saving, and LSP client contracts.
- `studio-terminal`: native PTY session management (`portable-pty` + `vt100`), bounded scrollback, shell discovery (distinct `pwsh`, Windows PowerShell, `cmd.exe`), resize, and lifecycle control.
- `studio-ai`: provider-independent LLM/embedding contracts (Ollama and OpenAI-compatible HTTP adapters), exact-cosine SQLite vector sidecar, hybrid FTS/vector retrieval, bounded context assembly, citation checks, conversation persistence, and hash-checked patch plans.
- `studio-app`: in-process application service layer with no dependency on `studio-ui` or `egui`. Owns:
  - `StudioApplication` (database connection, statistics, documents, labels, revisions, archives, indexing, context pack, Git repository access),
  - `manifest` (curated local library manifest schema and validator),
  - `ai` (semantic indexing and RAG orchestration),
  - `operation` (shared generic `OperationHandle<T>`, `OperationEvent<T>`, `OperationStatus`, and `ApplicationOperationError`),
  - `search_operation` (cancellable background FTS search with owned DB connection),
  - `library_operation` (cancellable background summary, documents, and archives snapshot with owned DB connection),
  - `reader_operation` (cancellable background label/source-path and first-document-reference resolution with owned DB connection),
  - `workspace_operation` (cancellable background workspace and Git snapshot plus async local Git actions: `add_remote`, `switch_branch`, `create_branch`, `diff`, `stage`, `unstage`, `commit`).
- `studio-cli`: command-line frontend consuming `studio-app`.
- `studio-ui`: native desktop frontend (`eframe`/`egui` + `egui_dock`) organized into `main.rs`, `menu_bar.rs`, `navigation.rs`, `workspace_tree.rs`, `pdf_reader.rs`, `dashboard_panel.rs`, `library_panel.rs`, `search_panel.rs`, `reader_panel.rs`, `archives_panel.rs`, `vc_panel.rs`, `editor_panel.rs`, `terminal_panel.rs`, `tasks_panel.rs`, `ai_panel.rs`, and `settings_panel.rs`.

## Application service boundary

Long-running or subprocess-backed operations are progressively moving behind typed, cancellable `studio-app` operation handles polled from the UI frame loop:

1. **Global Search (`SearchOperation`)** — owns an independent DB connection and worker thread; propagates `CancellationToken` into SQLite progress callbacks.
2. **Library & Archives Snapshot (`LibraryOperation`)** — loads summary statistics, bounded document lists, and archive summaries on an owned worker connection; refreshes on connect, indexing completion, or explicit refresh.
3. **Reader Resolution (`ReaderOperation`)** — resolves persistent labels, source file paths, and first document references off the egui frame thread.
4. **Workspace & Git Snapshot (`WorkspaceOperation`)** — runs `inspect_git_workspace`, `remotes`, `branches`, `changes`, and `history` off the egui frame thread. The Version Control pane renders cached snapshot state and refreshes asynchronously on workspace switch, manual refresh, or after Git actions.

### Remaining UI-to-application boundaries to extract

- Further decomposition of `crates/studio-ui/src/main.rs` into dedicated pane modules (`search_panel`, `terminal_panel`, `editor_panel`).
- AI and terminal lifecycle service consolidation.

## Key invariants

- No SQL is issued from `studio-cli` or `studio-ui`.
- Paths are not used as permanent document identity; revisions bind to SHA-256 and stable labels.
- Web catalog discovery and automatic remote source acquisition are out of scope; the library is curated via versioned local manifests.
- All file mutations in the editor and AI `EDIT` mode require explicit user approval, workspace path containment, and content-hash validation.
