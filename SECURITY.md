# Security

SpecWeave processes documents locally. It does not upload documents, source code, logs, or metadata and does not execute content discovered during scanning. Symlinks and common generated/private directories are skipped. File count, depth, text input, ZIP entry count, member size, aggregate expanded size, and compression ratio are bounded by parser/scanner policy.

ZIP entries with unsafe paths are rejected; symbolic links are not extracted; nested archives are not recursively processed. Files are read-only inputs. A file changing between scan and parse is rejected by a SHA256 check. PDF passwords are not requested or searched for. PDF extraction without a password is allowed only when the parser can open the document; permission flags are metadata and are not bypassed deliberately. OCR is not provided.

Parser state describes extraction/indexing only. It must not be interpreted as authenticity, provenance verification, current revision, license permission, or technical completeness. Those checks belong to later explicit verification workflows.

Keep user libraries, databases, cache, reports, local Cargo vendor sources, credentials, and logs outside the public repository. `.vendor`, `.dependency-bootstrap`, and local `.cargo/config.toml` are ignored. The project license remains undecided; no license file is included. Linux/macOS security behavior is not yet verified.

Runtime database access is mediated by the application service layer; frontend crates do not construct SQL queries. The ordinary runtime opens the native Studio schema. Legacy database support is restricted to explicit migration operations. Index workers support cancellation and report terminal status; database switching requests cancellation before dropping the connected application session. Indexing writes each document transactionally rather than wrapping the entire library in one transaction.

Workspace browsing canonicalizes the selected root, rejects relative paths that escape it, and does not follow symlinks/reparse points. Editor input is bounded and UTF-8 only; binary, unsupported, oversized, malformed, or mixed-newline files are reported instead of silently rewritten. Saves are explicit, check for external edits, and use a temporary/backup path for recovery. Opened code is never executed. Code search references are scoped to a workspace identity.

Official-source registry entries are metadata until verified. Local candidate staging checks size, format signature, and SHA256 but does not establish authenticity, license permission, or technical validity. Remote retrieval is not implemented; no network upload or unattended download occurs.

Mixed-newline UTF-8 files are displayed through a normalized in-memory view with editing disabled. A no-op save does not alter original bytes. The user must explicitly choose LF or CRLF conversion before editing; external-change hash checks continue to protect the file.

A4-R2 adds only typed database access to the first indexed reference on a document's current revision; the UI still resolves the persisted label through existing APIs. Reader path resolution stays confined to the configured library root. Accessibility preferences are local UI configuration. No new network client, PDF native runtime, or third-party parser was added in this change.
