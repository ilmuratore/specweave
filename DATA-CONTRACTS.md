# Data contracts

A document reference binds a stable document identity and immutable revision to a SHA256, locator, available page/section provenance, and source path. A code reference binds a workspace and repository to a relative path, optional commit, line interval, symbol, and committed or working-tree state.

Persistent labels retain their stored namespace for compatibility; new labels use a product-neutral namespace. Content changes create a new revision and content-qualified chunk labels. A path-only move is associated with an existing identity only when the content hash has a unique prior match. Ambiguous identical copies remain separate inventory paths and are reported as duplicates.

The scanner stores relative paths and caller-selected cache files. It does not silently delete database documents when files disappear; removal paths are reported for a future reconciliation step.
