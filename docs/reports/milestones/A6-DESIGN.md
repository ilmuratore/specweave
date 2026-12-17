# A6 Design: Source Acquisition and Knowledge Indexing

## Scope and baseline

This delivery extends the existing Rust services without changing the product architecture or production data. The verified development baseline was branch `a2/native-knowledge-engine`, HEAD `87dc674313d23b2719aac721e4e94ab478d4356f`. The worktree was already dirty at task start; its pre-existing A6 edits and unrelated files were preserved. No commit or push was created.

## Service boundaries

- `studio-app::OfficialSourceRegistry` owns a versioned local JSON registry, source metadata, field provenance, custom categories, revision records, and activity history.
- `studio-app::sources::acquisition` owns HTTPS checks, HTTP conditional validators, redirect validation, staged streaming downloads, resumable transfer metadata, byte limits, digest and format checks, quarantine, and explicit indexing/activation.
- `studio-indexer` owns parsing and indexing. Individual official files use the same typed document index service as the rest of the application. Archive members remain virtual locators and are never extracted to arbitrary filesystem paths.
- `studio-ui` calls the application service for manual source registration, checking, downloading/indexing, and revision history. The settings interval defaults to disabled. Scheduled downloads require the source's explicit authorization flag.
- `StudioApplication::context_pack` returns bounded, source-attributed context candidates from document and code search, filtered by producer, architecture, and revision. Each item retains a persistent label, source metadata, locator, page references, and a bounded excerpt. It does not invoke an AI service.

## Source and revision state

Registry metadata records the distinction between source-attested, maintainer-entered, inferred, and unknown values. `SourceStatus` carries update, integrity, indexing, and authenticity states; a matching ETag or Last-Modified is evidence about endpoint change state, not publisher identity or technical currency. SHA256 is used for byte identity and deduplication only. Every acquired revision is content-addressed in the configured library, retained after later updates, and indexed before the registry marks it active. Old database revisions remain addressable by revision/hash.

Downloads are HTTPS-only in production. Redirects are manual and bounded; each destination is resolved and checked against local/private/reserved ranges, then the validated addresses are pinned for the request. TLS verification remains enabled. Request/connect timeouts, retry count, concurrent operations, traffic and file sizes are bounded. Partial bytes are resumed only when range and recorded validator checks agree. Invalid signatures, hashes, formats, and size-limit cases are quarantined or retained as resumable staging according to the failure type.

## Archive policy

Path-based ZIP parsing reads the archive from a file and processes one selected member at a time. The parser never writes members to disk. It rejects unsafe member names, skips symbolic links, ignores unsupported/binary members, and bounds entry count (10,000), per-member expansion (16 MiB), aggregate expansion (64 MiB), expansion ratio (200), and configured archive input size. A bound reached during iteration returns indexed content with parser state `PARTIAL` and a reason. Nested archives are not recursively expanded.

The limits remain code-level parser ceilings combined with caller-configured archive input limits; a dedicated persisted archive-policy settings surface is not implemented. The current scanner default input limit is 16 MiB. Raising that limit permits larger compressed ZIP inputs but does not raise the parser's hard expansion ceilings.

## Operations and failure model

Manual checking/downloading runs in a worker and exposes verification/progress/completion events and cancellation. The optional in-process monitor checks registered sources at the configured interval, stops on cancellation/application shutdown, and downloads only an outdated source explicitly authorized for scheduled downloads. It does not discover vendor portals or create sources. No first-run or mass download occurs.

Indexing finishes before the registry switches its active revision. If parsing/indexing fails, the old active record remains and the new artifact is quarantined. SQLite indexing is transactional per document. The registry JSON and SQLite database are separate persistence systems, so a process crash between those commits can leave an indexed-but-not-active revision; retained content and activity records make this recoverable, but cross-store atomic commit is not claimed.

## Deferred A6 scope

No vendor catalog connectors, automatic portal discovery, known-missing-document catalog, recurring OS notification service, full archive extraction/repository analysis, comprehensive indexing of the real library, GUI context-pack export, or A7 AI work is claimed. These remain explicit limitations in `A6-REPORT.md` and `TRACKER.md`.
