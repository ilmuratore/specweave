# Security

SpecWeave processes documents locally. It does not upload documents, source code, logs, or metadata and does not execute content discovered during scanning. Symlinks and common generated/private directories are skipped. File count, depth, text input, ZIP entry count, member size, aggregate expanded size, and compression ratio are bounded by parser/scanner policy.

ZIP entries with unsafe paths are rejected; symbolic links are not extracted; nested archives are not recursively processed. Files are read-only inputs. A file changing between scan and parse is rejected by a SHA256 check. PDF passwords are not requested or searched for. PDF extraction without a password is allowed only when the parser can open the document; permission flags are metadata and are not bypassed deliberately. OCR is not provided.

Parser state describes extraction/indexing only. It must not be interpreted as authenticity, provenance verification, current revision, license permission, or technical completeness. Those checks belong to later explicit verification workflows.

Keep user libraries, databases, cache, reports, local Cargo vendor sources, credentials, and logs outside the public repository. `.vendor`, `.dependency-bootstrap`, and local `.cargo/config.toml` are ignored. The project license remains undecided; no license file is included. Linux/macOS security behavior is not yet verified.

Runtime database access is mediated by the application service layer; frontend crates do not construct SQL queries. The ordinary runtime opens the native Studio schema. Legacy database support is restricted to explicit migration operations. Index workers support cancellation and report terminal status; database switching requests cancellation before dropping the connected application session. Indexing writes each document transactionally rather than wrapping the entire library in one transaction.
