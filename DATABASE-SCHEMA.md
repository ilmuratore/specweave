# Database schema

Schema version 1 separates libraries, producers, devices, architectures, documents, immutable revisions and SHA256 blobs, pages, sections, chunks, references, labels and aliases, licenses, official sources, projects, repositories, source files, symbols, documentation-code relations, bookmarks, annotations, acquisition history, and FTS5 virtual tables.

The engine opens a clean database through the native Rust `rusqlite` backend. SQLite is bundled with the application and FTS5 is enabled. `rusqlite` backup support is available. The existing per-document indexing transaction preserves revision and FTS consistency, while a complete scan is not atomic; interrupted scans can be retried from cache/checkpoint. Schema migration rollback and backup restore remain covered by database tests; concurrent multi-process WAL stress behavior has not been verified.

Newly indexed records use `SOURCE_DOCUMENT` or `SOURCE_CODE`, and document type values distinguish `technical_document` and `source_file`. Parser metadata records parser name, version, extraction state, and notes. It does not imply source authenticity, currentness, or licensing verification.

The migrated production database reported by the maintainer is not used as the input for clean initialization. A clean database was initialized separately and populated from the configured active library; exact counts, failures, and searches are in the local A2 report. Production data remains outside this repository.
