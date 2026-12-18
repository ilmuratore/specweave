# SpecWeave Studio — Deep Cleanup and UI/UX Work Plan

Current-state note (2026-12-18): this is a retained planning snapshot whose audit base predates PR #5-#12. The current base includes PR #12 at `19444f77d7c782c639ce7625ebb0b684c82a7731`; the Project/Editor convergence is being implemented on `feature/project-explorer-editor-tabs`. See the current-status sections at the top of `TRACKER.md` and `ROADMAP.md`. The six wireframes have not received maintainer visual approval. Keep this plan and audit as history; do not treat their old base SHA as the current repository state.

Status: C0 inventory is complete and C1 is partially implemented. The UI assistant and settings responsibilities have been extracted into internal modules; this is a code-maintenance refactor, not a UI redesign. See `docs/development/C0-C1-CODE-REVIEW.md` for evidence, remaining boundaries, and the wireframe proposal.

## Baseline reviewed

- Updated base reviewed: `01c74d7389dfc84a1b8c8fb2858cb02ffce3eba7`; PR #1, #3, and #4 are included.
- Workspace contains 11 Rust crates: core, database, search, workspace, indexer, app, AI, editor, terminal, CLI, and UI.
- Before this cleanup, `crates/studio-ui/src/main.rs` contained 6,275 lines. Assistant and settings responsibilities now live in `ai_panel.rs` and `settings_panel.rs`; the remaining module still owns application state, pane dispatch, source/workspace/editor/Git views and task polling.
- Historical A3–A7.5 project reports now live under `docs/reports/milestones/`; temporary/local reports remain untracked and are not part of this cleanup.
- A6-R3 and A7.5 are explicitly partial. Live publisher checks, production library reconciliation, real-model answer quality, and interactive acceptance remain unverified.
- The maintainer reports that the source-management UI is confusing and the broader application UI/UX remains well below target.

## Work sequence

### C0 — Inventory and preservation

1. Record branch/head, worktree status, tracked/untracked inventory, ignored paths, repository object sizes, and current build/test evidence.
2. Categorize content: application source, tests/fixtures, project docs/contracts, reports, generated artifacts, private runtime data, and dependency vendor.
3. Keep library documents, databases, models, tokens, local settings, vendor trees, runtime binaries, and build outputs out of Git.
4. Decide which historical reports are authoritative. Move retained reports under `docs/reports/` only after updating ignore rules and links. Keep temporary/raw logs local.
5. Check every reachable commit for large files and leaked secrets before any history rewrite. Preserve existing history unless a confirmed sensitive/oversized object requires a reviewed rewrite.

### C1 — Architecture audit

Audit each crate with a responsibility map, dependency direction, public API list, persistence ownership, thread/task lifecycle, error model, and tests. Specifically inspect:
- `studio-ui`: rendering, state, actions, dialogs, docking, background tasks.
- `studio-app`: orchestration boundaries and duplicated UI-facing workflows.
- `studio-database` / `studio-indexer`: transactional/index consistency and parser contracts.
- `studio-ai`: provider boundaries, context assembly, privacy, citation and edit safety.
- `studio-editor` / `studio-terminal` / `studio-workspace`: filesystem boundaries and child-process/session lifecycle.
- `studio-cli`: command semantics and parity with application services.

No broad extraction before the dependency map and regression baseline exist. Refactor one module boundary at a time; preserve behavior and add tests for each move.

### C2 — Document lifecycle and source UX

Define document identity and revision invariants before changing storage. Main library view should show one logical document per row, current local and latest verified remote revision, separate availability/indexing/integrity/authenticity states, and a clear reason/evidence. Put prior revisions and alternate URLs in document details. Exclude or quarantine marketing/legal/navigation pages without destroying their discovery evidence. Download controls must reflect artifact eligibility and explicit authorization.

Required flows: library overview, category/vendor navigation, document details/history, check selected/vendor/library, missing/update/problem queues, activity history, and advanced source configuration.

### C3 — UI/UX discovery and design

Before UI implementation, document user roles, top workflows, navigation hierarchy, screen states, keyboard behavior, and error/recovery cases. Produce reviewable wireframes for:
1. Workspace/editor.
2. Library and document details.
3. Search/reader/citations.
4. Engineering assistant ASK/ANALYZE/EDIT.
5. Git and dockable terminal.
6. Settings/accessibility.

Design requirements: Italian/English consistency, high contrast, adjustable global and editor text size, large targets, keyboard navigation, resizable/dockable panels, discoverable actions, readable status and progress, and explicit empty/loading/error states.

### C4 — Implementation and acceptance

- Keep application logic out of rendering modules.
- Use small view modules and typed actions/state transitions.
- Maintain accessibility and existing workflows during incremental migration.
- Add behavior tests and synthetic integration tests; run UI smoke tests and request maintainer interaction checks for visual acceptance.
- Verify Windows first, then Linux; keep macOS claims unverified until tested.
- Track every incomplete feature in `TRACKER.md`.

## Exit criteria

- Repository inventory reviewed; no private library/model/database/vendor/runtime data tracked.
- Current build/test commands and toolchain documented and reproducible from a clean checkout.
- Architecture map and module decomposition approved before broad refactor.
- Document lifecycle UI presents one logical document and revision history clearly.
- Each principal screen has reviewed wireframe, accessible controls, and explicit failure states before implementation.
- Regression tests pass; interactive acceptance is separately reported and never inferred from compilation.
- Cleanup and UI/UX work land in focused PRs with exact file lists and no unreviewed history rewrite.

## Backlog to preserve

Keep the maintainer's pending items visible: PTY as a movable dock tab and shell launch reliability; LOG opening; Git remote branch tracking/parsing; PDF rendering sharpness, continuous scroll and text selection; real rust-analyzer; desktop notifications; RAG quality; Linux/macOS verification; production source/library reconciliation; overall refactoring; professional UI/UX redesign.

## Immediate next implementation batch

1. Complete C0 inventory and verify file/report policy.
2. Create an architecture map and a UI module responsibility map.
3. Fix the source-management user flows and document grouping before visual styling.
4. Extract UI modules only after documenting dependencies and establishing testable boundaries.
5. Present wireframes for maintainer review, then implement the redesigned flows incrementally.
