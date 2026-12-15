# Tracker

## P0
- [x] Build a sanitized Rust-source staging tree and public documentation locally.
- [x] Prepare local `main` commit `59dacae0f168ac05194a84bb6b7a8b4d69ec3dbf` with the requested subject and Simone Iengo as author.
- [x] Inventory 80 current non-audit files (4,534,837,394 bytes) and calculate streaming SHA256; 79 unique hashes, one exact-duplicate pair.
- [ ] Transfer repository to the configured development root (blocked: managed filesystem writes are limited to the documentation workspace).
- [ ] Configure/verify remote branch and publish (GitHub network unavailable; GitHub CLI unauthenticated; license approval remains pending).
- [ ] Deploy CLI to the configured portable production root (outside writable workspace; production directory absent).
- [ ] Verify backup, organize, and clean the library (backup not found in checked locations; no originals changed or removed).
- [ ] Migrate the database into production and retire/archive the prototype.

## A2 status
- A2.1 **PARTIAL** — stable toolchain and local locked dependency cache verified; crates.io unreachable. No `rusqlite` present in the copied cache. Current Windows SQLite system backend only; Linux/macOS not verified.
- A2.2 **PARTIAL** — recursive scanner, streaming SHA256, cache, additions/modifications/removals, unique content-move matching, duplicates, limits, symlink skipping, progress, cancellation, and resumable checkpoint implemented and unit-tested. A second full filesystem scan still hashes all files to detect same-size/same-time edits.
- A2.3 **PARTIAL** — bounded raw UTF-8 text extraction/chunking for Markdown/plain text and selected source/configuration types. PDF, archive, XLSX, and structured HTML parsers unsupported.
- A2.4 **UNSUPPORTED** — no PDF parsing/OCR; historical password-required PDF test limitation remains recorded in local history.
- A2.5 **PARTIAL** — archives are detected and explicitly not opened or executed. Member extraction and decompression safety tests are not applicable until a parser is added.
- A2.6 **PARTIAL** — text records enter SQLite/FTS transactionally per document, preserving SHA revisions and labels; source code and technical documents are distinguished. Folder-level transaction/tombstone synchronization is not implemented.
- A2.7 **NOT STARTED** — official-source discovery, coverage verification, and update monitoring remain deferred.
- A2.8 **PARTIAL** — typed scan progress and cancellation/checkpoint resume tested without GUI; CLI cancellation and database-commit-coupled checkpointing are not implemented.
- No GUI is available. The runtime has not been tested on Linux or macOS.
- Database, migration, backup, and CLI test fixtures are synthetic and generated locally; standard tests do not read user databases or library material.

## Preserved A0/A1 limitations
- A0 technical verdict remains NON PASS with administrative ACCEPTED WITH LIMITATIONS: the password-required encrypted-PDF regression test remained failed, and the historical D0 SHA256 baseline was unrecoverable.
- A1 verdict remains PARTIAL. The 77-source A0 hash manifest was reused, not physically rehashed in A1; live legacy database binary hash drifted while all 35 logical tables matched the read-only snapshot.
- `rusqlite` was unavailable in the local Cargo cache; current crates.io network access fails. The SQLite backend is Windows-verified only.
- No Rust GUI was delivered.

## Recovery R1
- Synthetic migration fixtures replaced the versioned tests' dependency on a private legacy SQLite snapshot. A synthetic end-to-end CLI integration test now covers init, text indexing, FTS search, and database verification.
- The complete local gate passed from fresh local clone `clean-checkout-r1d` at `817bef32204d273520d9433ece77e67c8dc6cb7b`; test suites use synthetic fixtures only.
- The source library backup was hash-verified locally for the 80 active non-audit source files. Production deployment, migration, reorganization, quarantine, and cleanup remain blocked until the E: destinations are writable.
- crates.io and GitHub remain unreachable in the current environment. No parser dependencies were added, and no remote push was made.
