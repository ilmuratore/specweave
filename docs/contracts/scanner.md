# Scanner Contract

Input: an explicitly configured library root, cache path, file/depth limits, and cancellation token. Output: path, original name, detected format, byte count, SHA256, stable document identity, parser status, and change state.

SHA256 is streamed in bounded buffers. Directory symlinks are skipped. Files under `.git`, `target`, `.specweave`, `node_modules`, and `__pycache__` are excluded. Supported UTF-8 text is bounded by the configured extraction byte ceiling and chunked deterministically on UTF-8 boundaries. Unsupported formats are inventoried and reported without content extraction.

A per-file pending checkpoint is persisted. Cancellation retains it. Every encountered file is re-hashed with SHA256 on resume; size and modification timestamp are metadata and never sufficient to reuse content results. Matching stored revisions skip parsing and database insertion, while changed content is processed again. The final cache update is atomic after enumeration completes. The database is reconciled per document; scan and database transactions are not jointly atomic.
