# Tracker

- [x] Preserve the Rust A0/A1 implementation as the starting foundation.
- [x] Create a sanitized local staging copy containing Cargo metadata and Rust sources only.
- [ ] Transfer to the configured development root (blocked: managed filesystem permits writes only inside the current documentation workspace).
- [ ] Verify/create remote origin and publish initial `main` commit (blocked: GitHub network unavailable; GitHub CLI reports no authenticated session; license approval pending).
- [ ] Create portable Release deployment (blocked: production destination outside writable workspace and does not exist).
- [ ] Verify backup and perform library reorganization (backup not found in checked locations; no destructive changes made).
- [ ] Complete P0 and migrate the production database.
- [ ] Implement A2 on a dedicated branch after P0 production setup.

## Preserved A0/A1 limitations
- A0 technical verdict remains NON PASS with administrative ACCEPTED WITH LIMITATIONS: one password-required encrypted-PDF regression test remained failed and the historical D0 SHA256 baseline was unrecoverable.
- A1 verdict remains PARTIAL. The 77-source A0 hash manifest was reused, not physically rehashed in A1; live legacy database binary hash drifted while all 35 logical tables matched the read-only snapshot.
- `rusqlite` was unavailable in the local Cargo cache; crates.io access is currently blocked. Windows SQLite backend only; Linux/macOS unverified.
- No Rust GUI exists. Parser/engine expansion has not begun.
