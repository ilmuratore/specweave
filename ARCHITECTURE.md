# Architecture

The workspace separates shared application contracts (`studio-core`), persistence (`studio-database`), query behavior (`studio-search`), local repository inspection (`studio-workspace`), recursive scanning and text extraction (`studio-indexer`), and CLI orchestration (`studio-cli`).

SQLite access remains behind `studio-database`. The current system-library backend uses Windows SQLite on Windows and expects a system SQLite library on Unix. Only Windows has been exercised; Unix and macOS support are unverified. Parser modules must declare support and limitations instead of claiming extraction for unsupported formats.

Scanner checkpoints and cache locations are supplied by the caller. Document identifiers are based on relative paths and preserved through uniquely identified moves from the cache; immutable content revisions are SHA256-bound. FTS writes happen per document in a transaction. The current CLI does not make an entire folder scan one database transaction.

User data does not belong in this repository. GUI, extension host, remote discovery, and AI integrations are not implemented.
