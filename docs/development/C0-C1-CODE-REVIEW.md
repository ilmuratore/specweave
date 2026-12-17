# C0/C1 code and repository review

Historical audit snapshot: findings below were recorded at base `01c74d7389dfc84a1b8c8fb2858cb02ffce3eba7`, before PR #5-#9. They are evidence for that review point, not a current audit of the post-PR #9 tree. Current operational status is maintained in `TRACKER.md` and `ROADMAP.md`; this historical review is retained intact.

Base reviewed: `01c74d7389dfc84a1b8c8fb2858cb02ffce3eba7`. The repository has 11 crates and 94 tracked files. PR #1, #3, and #4 merge commits are ancestors of this base. A scan of 396 unique reachable Git blobs found no blobs above 10 MiB, no obvious binary/data paths, and no high-confidence credential patterns. The sole private-key marker is a literal in the UI's sensitive-context regression test; no armored key block was found. The tracked tree contains no PDF, database, model, runtime DLL/executable, `.env`, token/secret-named file, or other obvious private-data artifact. The local checkout also contains ignored `data/`, `target/`, vendor/bootstrap directories and logs, plus untracked reports and test evidence. Those local files were preserved and excluded from this change. No history rewrite was attempted.

## Architecture and findings

| Area | Responsibility and evidence | Finding / status |
| --- | --- | --- |
| `studio-core` | Shared document, page, search and workspace types; `CancellationToken` and stable labels in `src/lib.rs`. | Direction is appropriate as a leaf crate. `StudioError(String)` erases error categories and context; confirmed technical debt, but changing it would affect every crate boundary and CLI/UI contract. |
| `studio-database` | SQLite schema, migration, query, revision and index writes in `src/studio.rs`; `index_document` uses `transaction`; tests cover migration and rollback. | Ownership is clear and transaction behavior has regression evidence. File is broad (storage plus query API), but no data-integrity defect was confirmed; further decomposition should preserve transaction boundaries. |
| `studio-indexer` | Bounded scan, hashing, parser dispatch, chunk/page persistence in `src/lib.rs`; format handlers in `src/parsers.rs`. | Correct dependency direction to core/database. Scanner and parser dispatch share a large module; potential next extraction, only if fixtures demonstrate unchanged ordering, limits and failure reports. |
| `studio-search` | FTS query/token normalization and application search in `src/lib.rs`; depends only on core/database. | Clear boundary; aliases are explicit. No confirmed defect found in this pass. |
| `studio-workspace` | Git status, explicit Git actions and async remote tasks in `src/lib.rs`; task tests cover off-thread completion/timeout and selected-path actions. | Process work is separated from rendering. Remote tracking/path parsing remain incomplete per `TRACKER.md`, not a cleanup fix. |
| `studio-editor` | Workspace-safe browsing, bounded file open/save, document dirty/external-change state and LSP lifecycle in `src/lib.rs`. | File safety and process lifecycle are colocated in a large crate root. LSP shutdown is explicit; a real rust-analyzer integration and interactive acceptance remain future work. |
| `studio-terminal` | Shell discovery in `src/lib.rs`; PTY child/session and screen state in `src/pty.rs` and `src/screen.rs`. | PTY is GUI-independent. Child polling and termination are implemented; dockable multi-session UX and shell launch reliability remain maintainer-reported issues. No terminal behavior was changed here. |
| `studio-ai` | Provider validation/network and token handling (`provider.rs`), bounded retrieval/citations (`rag.rs`), SQLite vector storage (`vector_store.rs`), scoped context and patch policy (`assistant.rs`). | Privacy, citation and edit constraints have focused tests. UI still owns AI task setup and conversation persistence, while `studio-app/src/ai.rs` owns semantic indexing/RAG orchestration; this is a confirmed split responsibility. Moving it safely needs a cancellable app task API and a UI state migration, so it remains deferred. |
| `studio-app` | `StudioApplication` façade in `src/lib.rs` composes database, indexing, search, workspace, source/catalog and lifecycle services; separate `ai.rs`, `sources/`, `catalog.rs`, `lifecycle.rs`. | It is the shared CLI/GUI application boundary, but `lib.rs` exposes a broad public façade and source acquisition has a large `sources/acquisition.rs` (download, validation, verification, quarantine and indexing). Confirmed size/coupling debt; no safe API reduction was necessary for this lot. |
| `studio-cli` | Typed Clap commands and output/exit handling in `src/main.rs`; integration tests cover indexing. | Calls `studio-app`, so dependency direction is sound. Command parity and error stringification deserve separate CLI contract review; no command behavior changed. |
| `studio-ui` | `main.rs` owns settings/state, event polling, docking, and the dashboard/library/search/reader/workspace/terminal/Git/editor/tasks/sources views. Dedicated modules already existed for menu, PDF reader and workspace tree. | Confirmed oversized module and UI-owned AI/settings responsibilities. This lot extracted assistant and settings views to focused modules. Remaining state, source lifecycle, document panels and Git/editor interactions still share `StudioState`; do not split them by blind text movement. |

## UI decomposition and UX audit

The current 12 dock panes are declared by `Pane` and dispatched in `StudioTabViewer::ui` in `crates/studio-ui/src/main.rs`: Dashboard, Library, Search, Reader, Archives, Workspace, Terminal, Version Control, Editor, Tasks, Sources, AI and Settings. `settings_panel.rs` now owns settings rendering. `ai_panel.rs` owns assistant task setup, context safety checks, conversation persistence, citation labels and assistant rendering. `pdf_reader.rs`, `workspace_tree.rs` and `menu_bar.rs` remain their existing focused modules. The main entry module fell from 6,275 to about 5,200 lines; the extracted modules are internal and do not add crate-public API.

Next information architecture for wireframe review:

1. **Library:** a single row per logical document, current local revision and verification/update state visible; history, alternate locations and evidence in a document details view. Separate queues for missing, updated, failed and unverified items.
2. **Sources:** catalog/vendor navigation, document eligibility and explicit authorization, then check/download/verify activity with a reason for each state. Keep source configuration behind an advanced section.
3. **Workspace:** editor as the primary work surface, terminal as a dockable tab with explicit shell/session state, and Git status/actions scoped to selected paths.
4. **Reading and search:** results retain citation identity and open the reader at the cited page; PDF needs a sharpness/continuous-scroll proposal. LOG opening belongs in a deliberate text/log viewer flow.
5. **Assistant:** ASK, ANALYZE and EDIT remain distinct; evidence/citations and proposed file changes are inspectable before approval.
6. **Settings/accessibility:** global, editor and reader text size; contrast; large controls; keyboard paths; clear empty/loading/error/recovery states.

Wireframes and maintainer acceptance are required before visual implementation for all six areas. The current view labels/layout are not a UX redesign or acceptance claim. Maintainer-reported problems retained in `TRACKER.md`: confusing source management and duplicate revisions, terminal docking/shell startup, PDF sharpness/scrolling, LOG opening, Git branch tracking, and readability/hierarchy.

## Limits and next technical steps

- Confirmed defects corrected in this lot: none; this lot is a behavior-preserving responsibility extraction. Existing migration, citation, privacy, docking, and UI tests cover the moved behavior.
- Confirmed cleanup: the UI assistant and settings responsibilities have dedicated internal modules; no tracked artifact was deleted or moved.
- Next safe refactor: extract state transitions for source/catalog tasks behind an application-owned task/event API, first defining cancellation, completion and error ownership. Keep current source persistence and network behavior until those tests exist.
- Broader future work: structure `StudioError` by category, split scanner/parser dispatch and database query areas behind their existing APIs, and reduce the `StudioApplication` façade only with CLI/GUI contract tests.
- UX, live publisher portals, Ollama/model quality, GUI interaction, Linux and macOS were not validated by this code review.
