# Data contracts

A document reference binds a stable document identity and immutable revision to a SHA256, locator, available page/section provenance, and source path. A code reference binds a workspace and repository to a relative path, optional commit, line interval, symbol, and committed or working-tree state.

Persistent labels retain their stored namespace for compatibility; new labels use a product-neutral namespace. Content changes create a new revision and content-qualified chunk labels. A path-only move is associated with an existing identity only when the content hash has a unique prior match. Ambiguous identical copies remain separate inventory paths and are reported as duplicates.

The scanner stores relative paths and caller-selected cache files. It does not silently delete database documents when files disappear; removal paths are reported for a future reconciliation step.

Parser output carries parser identity/version, extraction state (`VERIFIED`, `PARTIAL`, or an explicit error), format-specific locator, and notes. This state describes extraction only. It is not proof of authenticity, official provenance, current revision, license permission, or technical completeness. PDF locators use physical page numbers when available; printed numbering remains absent unless extracted. Workbook locators identify sheet and row; ZIP locators include the member path and member SHA256. Files larger than the configured parser input limit are not read into the parser. ZIP processing is bounded and does not recurse into nested archives.
