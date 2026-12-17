# A3-R1 report

## Result

The A3-R1 refactor is implemented and passes the local Windows offline build/test gates. It is not marked fully accepted because the maintainer's graphical acceptance remains pending.

## Changes

- Introduced `studio-app` as the shared typed application-service boundary used by CLI and GUI.
- Made ordinary database access native Studio-schema-only; low-level SQLite types/query APIs are internal. Legacy migration remains explicit and isolated.
- Consolidated document inventory, search, label resolution, revisions, archive summaries, source path resolution, workspace status, verification, backup/restore, and indexing APIs.
- Corrected native page-reference resolution and removed GUI/CLI dependency on legacy FTS/label tables.
- Cleared stale search/document state when reconnecting databases; cancellation requested on database switch.
- Unified index progress/reporting and clear progress on terminal completion; worker-start and disconnected-channel cases are handled.
- Added three synthetic application E2E tests and adjusted the synthetic CLI indexing test for the shared report contract.

## Verification

| Check | Result |
|---|---|
| `cargo fmt --all -- --check` | PASS |
| `cargo clippy --offline --locked --workspace --all-targets -- -D warnings` | PASS |
| `cargo test --offline --locked --workspace` | PASS, 24 tests |
| `cargo build --offline --locked --workspace` | PASS |
| `cargo build --offline --locked --workspace --release` | PASS |
| GUI visual acceptance by maintainer | NOT RUN / pending |
| Production DB/library mutation | NOT RUN; untouched |
| Cross-platform validation | NOT VERIFIED |

The detailed test log summary is stored locally in ignored `docs/reports/A3-R1-TEST-EVIDENCE.md`.

## Gate

A3-R1 code and automated acceptance gates: PASS. Overall A3-R1 acceptance: PARTIAL pending maintainer visual verification. A4 has not been started.
