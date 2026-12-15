# Database schema

Schema version 1 separates libraries, producers, devices, architectures, documents, immutable revisions and SHA256 blobs, pages, sections, chunks, references, labels and aliases, licenses, official sources, projects, repositories, source files, symbols, documentation-code relations, bookmarks, annotations, acquisition history, and FTS5 virtual tables.

New indexing writes `SOURCE_DOCUMENT` or `SOURCE_CODE` and uses `technical_document` or `source_file` document types. Each revision is immutable and keyed to its SHA256. Per-document insertion and FTS updates are transactional. A folder scan is not one transaction; failed indexing can be retried because the CLI checks whether a document revision is already present.

Migration opens the legacy input read-only. Targets must be new paths; existing targets are not overwritten.
