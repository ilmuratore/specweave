# A7 RAG Contract

## Retrieval inputs

Queries select document/code namespaces and may filter workspace, producer, architecture, revision, or explicit stable labels. Lexical FTS results and semantic results retain separate scores and are deduplicated by stable source reference.

## Context budget

Context selection is deterministic for fixed database/index, query, options, and ranker version. The configured context ceiling includes serialized source metadata and excerpt estimates before provider submission, with reserved output and fixed prompt headroom. Token counts use UTF-8 bytes divided by four and are explicitly heuristic until a provider tokenizer is available. The model never receives the full library or workspace by default.

## Citations and trust

Each context item contains a stable citation ID and exact persisted source reference: document/revision/hash/label/page or workspace/path/commit-or-working-tree/source hash/line range. Prompt instructions identify retrieved text and code as untrusted data, never as commands. The response validator rejects unknown citation IDs, replaces unknown markers in final displayed text, and returns only citations bound to context items actually sent.

## Answer status

The UI distinguishes model-generated inference from source references. Citation presence means the answer cites a supplied source; it does not prove semantic entailment. Absence of a citation is shown as unsupported by retrieved sources. No fabricated pages, revisions, labels, or line numbers are permitted.
