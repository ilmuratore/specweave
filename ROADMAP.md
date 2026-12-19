# Roadmap

## Current baseline (consolidation pass)

- Branch: `feature/application-service-workspace`.
- Architecture direction: **core → contract (`studio-app`) → frontend (`studio-cli` / `studio-ui`)**.
- Completed service boundaries (unified on generic `OperationHandle<T>` in `crates/studio-app/src/operation.rs`):
  - **Global FTS Search (`SearchOperation`)** in `crates/studio-app/src/search_operation.rs`.
  - **Library & Archives Snapshot (`LibraryOperation`)** in `crates/studio-app/src/library_operation.rs` — removes per-frame synchronous `documents(500, 0)` and `archives()` SQLite reads from the Library and Archives panes.
  - **Reader Resolution (`ReaderOperation`)** in `crates/studio-app/src/reader_operation.rs` — removes per-frame synchronous `resolve_label` / `resolve_source_path` and `first_document_reference` calls.
  - **Workspace & Git Operations (`WorkspaceOperation`, `GitActionOperation`)** in `crates/studio-app/src/workspace_operation.rs` — removes both per-frame synchronous Git reads and click-triggered synchronous Git mutations/diffs from the Version Control pane.
- Extracted UI modules: all 9 functional panels (`dashboard_panel.rs`, `library_panel.rs`, `search_panel.rs`, `reader_panel.rs`, `archives_panel.rs`, `vc_panel.rs`, `editor_panel.rs`, `terminal_panel.rs`, `tasks_panel.rs`) alongside `ai_panel.rs`, `settings_panel.rs`, `pdf_reader.rs`, `workspace_tree.rs`, `menu_bar.rs`, and `navigation.rs`.
- Repository cleanup completed: obsolete logs, historical milestone reports/JSON outputs, superseded docs, old vendor/bootstrap directories, unused `[dev-dependencies]`, and outdated discovery scripts removed; automated test suite cleared temporarily to be rewritten cleanly against the consolidated contracts.

## Next engineering steps (in order)

1. **Fresh test suite:** rebuild focused synthetic unit and integration tests for each stabilized crate contract (`studio-core`, `studio-database`, `studio-indexer`, `studio-app`, `studio-workspace`, `studio-editor`, `studio-terminal`, `studio-ai`).
2. **Slim down `ai_panel.rs`:** move AI worker orchestration and context filtering into `studio-app`.
3. **PDF Reader improvements:** continuous scrolling, text selection, progressive thumbnails, geometry highlights, and active-render cancellation.
4. **Cross-platform & release:** verify Linux/macOS builds, packaging, and real-model AI/RAG quality evaluation.

## Manual GUI acceptance order

1. **Project / Editor:** open/switch synthetic projects, tab reuse by canonical path, edit/save, dirty-close confirmation, dock layout migration.
2. **Terminal:** `pwsh` 7, Windows PowerShell (documented `0xFFFF0000` ConPTY issue), `cmd.exe`, two sessions, rename, resize, close, Ctrl+C.
3. **Library:** validate curated JSON manifest against a synthetic directory.
4. **Search / Reader:** citation navigation, PDFium and indexed-text fallback, keyboard focus recovery.
5. **Assistant:** `ASK`/`ANALYZE`/`EDIT` modes, context inspection, preview/approval before edits.
6. **Archives / Logs:** supported/partial/unsupported/protected states, bounded tail reads.
7. **Git:** async snapshot loading, remotes, branch switching/creation, stage/unstage, commit, diff, cancellable remote ops.
8. **Settings / Accessibility:** keyboard focus, contrast, scaling, large controls, empty/error states.
