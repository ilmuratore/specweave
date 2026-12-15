# Roadmap

## 0.1.0-alpha foundation
- Rust CLI, workspace separation, locked dependencies.
- Native SQLite schema, FTS5 query, migration, backup and integrity primitives.
- Read-only local Git inspection.
- Recursive scan with streaming hashes, incremental cache, move/removal/dedup reporting, and resumable per-file checkpoints.
- Bounded UTF-8 text chunking and FTS indexing for supported plain-text/documentation/source formats.

## Next: complete native knowledge engine
- PDF parser and explicit encrypted/damaged/scanned-page states.
- Safe archive listing and bounded member extraction.
- XLSX and structured HTML parsing.
- Transactional scan checkpoints tied to successful database indexing; persistent tombstones for removals.
- Parser fixtures, benchmark suite, and database update/recovery verification.
- Cross-platform SQLite backend validation.

## Later
- Desktop GUI, editor, document reader, and extension API.

Every feature remains incomplete until exercised by tests on supported platforms. No GUI or cross-platform compatibility is claimed today.
