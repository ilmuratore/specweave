# Database schema

Schema version 1 is created and migrated transactionally by `studio-database`. It separates libraries, producers, devices, architectures, documents, immutable revisions and SHA256 blobs, pages, sections, chunks, references, labels and aliases, licenses, official sources, projects, repositories, source files, symbols, documentation-code relations, bookmarks, annotations, acquisition history, and FTS5 virtual tables.

The previous database is opened read-only during migration. Migration targets must be new paths; existing targets are not overwritten. See the migration implementation and tests for exact constraints and recovery behavior.
