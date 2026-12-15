# Architecture

The workspace separates application contracts (`studio-core`), persistence (`studio-database`), query behavior (`studio-search`), local repository inspection (`studio-workspace`), and the command-line adapter (`studio-cli`).

SQLite access is isolated behind `studio-database`. The current platform binding uses the Windows system SQLite library and an external SQLite library on Unix. Only Windows has been verified. A future backend replacement must preserve schema, foreign-key, transaction, backup, FTS5, and label-resolution contracts.

User data is not part of this source tree. Runtime paths must be supplied by configuration or command arguments rather than embedded personal paths.

The GUI and extension host are not implemented. Future modules must consume typed core APIs rather than duplicate storage or indexing logic.
