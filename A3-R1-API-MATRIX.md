# A3-R1 API and code disposition matrix

| Previous caller or API | Refactored API / owner | Disposition | Validation |
|---|---|---|---|
| GUI raw SQL and direct SQLite access | `StudioApplication` (`studio-app`) | Removed from GUI | Source scan and workspace Clippy/build |
| CLI raw SQL and direct low-level DB access | `StudioApplication` | Removed from ordinary CLI | Source scan and CLI integration test |
| Public low-level `Database` / `QueryRow` | Internal `studio-database` types | Restricted to persistence crate | Workspace build |
| Legacy/native mixed inventory and document APIs | Native-only `StudioStore` typed methods | Replaced | Application E2E |
| `content_fts` legacy search path | `StudioApplication::search` → native `StudioStore::search` | Removed from ordinary search | E2E search on synthetic native DB |
| `document_by_label` legacy resolution | `StudioApplication::resolve_label` → native `StudioStore::show_label` | Removed from reader path | E2E persistent-label resolution |
| Separate GUI and CLI indexing orchestration | `StudioApplication::index_library` | Consolidated | E2E index and CLI integration |
| Direct GUI workspace inspection service | `StudioApplication::workspace_status` | Consolidated | Existing workspace unit test / build |
| Legacy DB migration | Explicit migration API and `migrate-legacy` CLI command | Isolated; retained | Existing synthetic migration tests |
| Redundant `studio-*` CLI commands | Aliases on canonical commands | Consolidated with compatibility aliases retained | CLI integration and build |
| Native page locator selected using document ID | Revision-aware page resolution | Bug fixed | E2E opening reference |
| Index progress maintained after completed operation | Typed terminal report clears progress | Bug fixed | UI code path review; completion contract exercised by E2E |
| Old results kept after DB reconnect failure | Clear-before-connect session state | Bug fixed | Reconnect/error E2E |
| Worker send/spawn errors ignored | Cancellation on channel loss; named worker spawn errors surfaced | Bug fixed | Build/Clippy; runtime failure injection not performed |

No existing user data was deleted, migrated, or rewritten during this refactor. The maintainer's pre-existing untracked bootstrap note is preserved.
