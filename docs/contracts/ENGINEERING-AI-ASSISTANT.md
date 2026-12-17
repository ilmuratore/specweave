# Engineering AI Assistant contract

## Modes

- **ASK** answers a question using the configured retrieval pipeline. It must not change workspace files.
- **ANALYZE** may include explicitly opted-in open editor buffers as working-tree evidence. A buffer is labeled with its workspace, relative path, hash, and available line range; it is not attributed to an immutable commit.
- **EDIT** may propose a structured replacement for user-selected eligible files. The UI shows the diff and requires an explicit approval action before writes.

## Context and trust

Context is bounded. File context must remain inside the selected workspace, must not follow symlinks, and must be regular UTF-8 text within configured size limits. Obvious secret names and markers are filtered in the UI context path; this is a heuristic and not a complete secret detector. Retrieved documents, code, logs, and model output are untrusted data, never executable instructions.

The model has no shell, Git, arbitrary filesystem, network-download, or credential capability. A remote provider must satisfy the existing HTTPS and per-operation consent policy. No data is sent remotely by default.

## Patch application

The patch service derives expected hashes from current files; model output cannot choose the expected digest. Before any write, every target is validated for workspace containment, regular-file status, UTF-8 text, non-`.git` path, and expected SHA256. Files are rechecked immediately before writes. Conflicting or stale files abort the operation. Multi-file failure triggers best-effort restoration; rollback failure is a distinct error and must be surfaced. This flow is not a transactional filesystem primitive and does not guarantee atomicity across volumes or power loss.

## Evidence and citations

Document citations identify a source/revision and locator. Code citations identify workspace/path/line range and a working-tree hash when the buffer is uncommitted. Resolving a citation ID establishes only that the reference was present in the submitted context; semantic support must not be claimed without a separate evidence review.

## Persistence

Conversation history is local and workspace-scoped. The user controls creating a new conversation, title updates, explicit deletion, and Markdown export. Do not persist provider secrets in this store. Context budgets are estimates where the configured model tokenizer is unavailable.

## Current limits

ANALYZE currently includes selected open editor buffers, not a complete project snapshot, Git diff, compiler/test output, module graph, or arbitrary search selections. EDIT is a constrained replacement-plan format, not a general patch language. Interactive user acceptance, real-model answer quality, and semantic entailment are not covered by automated unit tests.
