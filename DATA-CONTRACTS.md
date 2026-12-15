# Data contracts

Document references bind a document identity and immutable revision to a SHA256, locator, and available page/section provenance. Code references bind a workspace and repository to a relative path, optional commit, line interval, symbol, and committed or working-tree state.

Labels are persistent identifiers and must not silently redirect to a different revision. Search results must retain document identity, revision, content hash, and locator. The current foundation exposes database and workspace APIs; complete scanner/parser contracts are not yet implemented.
