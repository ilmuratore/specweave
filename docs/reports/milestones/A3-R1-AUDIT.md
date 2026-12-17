# A3-R1 audit

## Scope and baseline

Audit/refactor on the current `a2/native-knowledge-engine` working tree. This work was performed only in `E:\specweawe`; no Torven repository, production database, or document library was modified. Current HEAD at audit start: `628ec1ef669b5bea4199e3eb69a85ca06a898d93`. Existing maintainer edits in `crates/studio-database/src/lib.rs` and untracked `docs/development/A2-A3-DEPENDENCY-BOOTSTRAP.md` were preserved in intent and content respectively; the native inventory behavior from the maintainer DB edits was moved behind `StudioStore`.

## Findings and disposition

| Finding | Disposition | Evidence / destination |
|---|---|---|
| GUI direct/raw database access coupled to SQL/schema details | Removed | UI calls `StudioApplication`; frontend raw DB imports and SQL absent |
| CLI duplicated native/legacy access routes | Consolidated | CLI calls the same application service; explicit migration remains isolated |
| Legacy `content_fts`/`document_by_label` assumptions in ordinary runtime | Removed from GUI/CLI paths | Native `StudioStore::search` and `show_label` resolve native schema |
| Page lookup used wrong identity in label resolution | Fixed | Uses revision identity for page locator; E2E reference resolution test |
| Separate UI and CLI indexing orchestration | Consolidated | `StudioApplication::index_library` and typed `IndexOperationReport`/`IndexProgress` |
| Index progress stayed visible after terminal result | Fixed | Terminal messages clear progress and receiver |
| Database reconnect retained stale UI results | Fixed | State/results/selection/report cleared before reconnect |
| Worker ignored receiver loss / worker spawn failure | Fixed | Worker cancellation on send failure; named thread spawn error surfaced |
| UI could switch DB while indexing continued | Fixed | Database switch requests cancellation |
| Settings write could leave stale temporary data on early failure | Review follow-up | Existing replacement flow tested by compilation only; filesystem failure injection not included |
| Low-level SQLite surface was exposed to frontends | Restricted | `Database` and query row are crate-private; `StudioStore` is the public persistence API |
| Migration-specific legacy code | Retained, isolated | Explicit migration-only `legacy_fts5_available` and migration APIs |
| Potential duplicate aliases in deployment CLI | Consolidated with compatibility aliases | Canonical commands retained; `studio-*` aliases map to same handlers |
| Dead/dependency surface in CLI/UI | Reduced | GUI and CLI now depend on `studio-app`, not direct DB/indexer/search/workspace crates |

## API and code disposition matrix

| Old surface / responsibility | New owner/API | Status |
|---|---|---|
| Raw database open/query, `Database`, `QueryRow` | Internal `studio-database` implementation | Internalized |
| Legacy dual-purpose inventory/document APIs | `StudioStore::inventory_summary`, `list_documents`, `document` | Replaced by native-only API |
| `content_fts` search adapter | `StudioApplication::search` → `studio-search` → native `StudioStore::search` | Removed from ordinary path |
| Legacy label lookup | `StudioApplication::resolve_label` → native `StudioStore::show_label` | Removed from ordinary path |
| GUI indexing loop | `StudioApplication::index_library` | Consolidated |
| CLI indexing loop | Same application API | Consolidated |
| GUI Git/database/parser service calls | Typed `StudioApplication` methods | Consolidated |
| Legacy database migration | Explicit migration API / `migrate-legacy` command | Isolated, retained |
| CLI compatibility command names | Clap aliases to canonical command handlers | Retained where scripts may rely on names |

## Test evidence

Synthetic application E2E tests exercise connection, dashboard/list, search, label/reference, metadata, revisions, archive summaries, indexing, cancellation, database switching, and connection errors using application APIs shared with the GUI. Full validation results and log paths: `docs/reports/A3-R1-TEST-EVIDENCE.md` (local/ignored).

## Limitations

Maintainer visual GUI acceptance is pending. Graphical PDF rendering is not implemented. Filesystem failure injection for settings replacement was not added. Indexing commits per document, not as one library-wide transaction. No claims are made about production DB/library changes or cross-platform GUI behavior.
