# Tracker

## Current state — Consolidation & Service Boundary

- **Branch:** `feature/application-service-workspace`
- **Completed in this pass:**
  - Deep cleanup of obsolete root logs (`.codex-*.log`, `.a4-*.log`), root report dumps (`A6-*`, `A7-*`), `docs/reports/`, `docs/design/`, superseded `docs/development/` notes, and removed discovery/catalog scripts (`Verify-OfficialCatalogs.ps1`, `Repair-SourceRegistry-Separation.ps1`, `Stage-Archive-Reindex.ps1`).
  - Removed all existing standalone test directories and `#[cfg(test)]` modules per maintainer request so the test suite can be rebuilt cleanly after refactoring.
  - Extracted generic `OperationHandle<T>` / `OperationEvent<T>` / `OperationStatus` / `ApplicationOperationError` into `crates/studio-app/src/operation.rs` and refactored `search_operation.rs`, `library_operation.rs`, `reader_operation.rs`, and `workspace_operation.rs` to reuse it (removing ~500 lines of duplicated worker boilerplate).
  - Extracted all 9 functional panels (`dashboard_panel.rs`, `library_panel.rs`, `search_panel.rs`, `reader_panel.rs`, `archives_panel.rs`, `vc_panel.rs`, `editor_panel.rs`, `terminal_panel.rs`, `tasks_panel.rs`) out of `crates/studio-ui/src/main.rs` (~4,330 lines down to ~2,670 lines).
  - Moved click-triggered Git actions (`add_remote`, `switch_branch`, `create_branch`, `diff`, `stage`, `unstage`, `commit`) into `studio-app::workspace_operation::GitActionOperation` backed by `OperationHandle<T>`.
  - Removed unused `[dev-dependencies]` (`lopdf` from `studio-ui`, `zip`/`lopdf` from `studio-app`).
  - Updated `crates/studio-ui/src/main.rs` to poll `WorkspaceOperation`, `LibraryOperation`, and `ReaderOperation` asynchronously, removing per-frame synchronous `git remote`, `git log`, `documents(500, 0)`, `archives()`, `resolve_label`, and `resolve_source_path` calls.
  - Rewrote `README.md`, `ARCHITECTURE.md`, `ROADMAP.md`, and `TRACKER.md` to reflect the current codebase without obsolete A6 web-discovery claims.

## Retained constraints & known issues

- Web catalog discovery, remote source acquisition, and scheduled downloads remain removed (superseded by curated local JSON manifests).
- `docs/contracts/` and `docs/development/active/` (C3 wireframes) are preserved.
- Windows PowerShell 5.1 under ConPTY reproduces `0xFFFF0000` / `System.Net.ServicePointManager`; PowerShell 7 (`pwsh`) and `cmd.exe` are distinct profiles.
- Real `rust-analyzer` operation, PDFium graphical rendering, real-model AI/RAG evaluation, and Linux/macOS builds remain environment-dependent / unverified.
- No project license file has been added pending maintainer approval.

## Next step

Proceed with the remaining `studio-app` service extractions (library/archive snapshots, reader label resolution) and split `crates/studio-ui/src/main.rs` into dedicated pane modules.
