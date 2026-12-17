# SpecWeave Studio — A7.1–A7.3 Design and Consolidation

## Baseline and preservation

- Branch `a2/native-knowledge-engine`, starting HEAD `87dc674313d23b2719aac721e4e94ab478d4356f`.
- The A6/A6-R1 worktree was dirty before this task and remains preserved. The `.git` directory is read-only in this execution environment; no staging, commit, reset, or push was performed.
- A6/R1 still has no successful official-portal verification in the sandbox; the selected large-archive reindex remains staging-only and partial; notifications and full production reindex remain open. A5's 64-vs-55 historical test-count discrepancy remains unreconciled.
- Several paths are shared between the unfinished A6 consolidation and A7.1–A7.3 edits. The exact combined local staging/commit command is recorded in `A7-REPORT.md`; the A6-only staging list must not be used on this evolved worktree because it would stage A7 hunks in those shared files.
- Private audit reports, library/database data, `.vendor*`, `.dependency-bootstrap`, `.cargo/config.toml`, `target/`, and credentials are excluded from the command.

## A7 architecture

`studio-ai` defines local provider contracts, HTTP adapters, model listing, batch embeddings, streaming, context-budget and citation behavior, and a versioned SQLite vector sidecar. `studio-database` remains sole owner of the document database. Vectors are stored separately and keyed by stable source reference, content SHA256, embedding model ID/version, and strategy version. `studio-app` exposes shared indexing and hybrid RAG APIs; GUI workers call those APIs without SQL.

Provider adapters currently target Ollama's tags/embed/chat endpoints and OpenAI-compatible models/embeddings/chat-completions endpoints. Ollama loopback is the default. Remote content calls require HTTPS and explicit per-operation consent; no cloud request was made. API tokens are only represented by an ephemeral redacted type, and the UI has no credential entry workflow. Successful model listing does not verify model-specific embedding/generation operation support.

Exact cosine search is the initial measured baseline; no approximate index is introduced. FTS5/vector fusion uses reciprocal-rank fusion. Context counts use the explicit UTF-8 bytes/4 estimate with overhead and output headroom. Retrieved text/metadata are JSON-encoded as untrusted data; there are no tool or file-operation capabilities. Citation markers resolve only to sources in the exact context pack.

## Dependency and compatibility decision

The implementation reuses vendored `reqwest 0.13.5`, `rusqlite 0.44.0`, `serde`, `serde_json`, `sha2`, and existing application crates. No new third-party crate was added; reqwest's existing dependency is enabled with its `json` feature. Offline locked build/test gates pass with Rust 1.99.1 on Windows. The declared Rust 1.96 minimum and Linux/macOS remain unverified.

## Scope and limitations

No model runtime or model download was added. No semantic indexing was started on the real library. No real local model or cloud provider was verified. The UI was built but not interactively accepted. A7.4/A7.5/A8, MCP, embeddings on production data, cloud credential entry, and approximate vector indexes remain out of scope.
