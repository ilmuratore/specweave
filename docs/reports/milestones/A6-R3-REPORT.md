# A6-R3 — Document lifecycle and library management

Date: 2026-12-16. Repository branch `a2/native-knowledge-engine`; starting and final source HEAD during this work: `87dc674313d23b2719aac721e4e94ab478d4356f`. No commit or push was created.

## Verdict

**PARTIAL — automated regressions pass; external and interactive acceptance remains pending.** A6-R3 lifecycle and acquisition safeguards are implemented for the tested synthetic cases. The full requested source-management experience and live source verification are not complete.

## Work completed

- Preserved the existing versioned source and catalog registries and their non-destructive migration path. An identical already-present catalog copy is accepted idempotently; a different copy is not overwritten. Schema mismatch, truncated JSON, same-path configuration, and write conflicts are surfaced with the affected path rather than silently replaced by an empty registry.
- Added candidate resource classification, explicit quarantine/exclusion, canonical URL and publication identity handling, alternate URLs, logical-document identity and revision grouping. Different physical revisions remain distinct. Numeric revisions use numeric comparison; unknown/incomparable revisions are not ordered by string comparison.
- Discovery UI filters by selected catalog or an explicit global view, hides excluded candidates, groups candidate revisions, and gates download actions on resource eligibility. Candidate registration/acquisition is user-selected; discovery does not trigger a catalog-wide download.
- HTML publication pages without an artifact URL are treated as non-downloadable partial evidence. Source scheduling rejects quarantined, excluded, HTML-only, or otherwise ineligible records. Restricted access and missing-resource responses have distinct states; 403 is not bypassed.
- Improved local operation diagnostics to distinguish absent database/library/staging paths, file-vs-directory errors, and a non-directory parent. No error is hidden by defaulting to an empty store.
- Added a read-only application reconciliation service that compares scan results, database records, source records, and catalog evidence using separate fields for physical availability, indexing, local integrity/change, update state, and authenticity evidence.

## Regression evidence

Synthetic tests cover JSON registry/catalog cross-loading, truncated and mismatched JSON preservation, migration idempotency, catalog filtering, administrative/nontechnical results, alternate URL and revision handling, nonnumeric version ambiguity, selected-candidate acquisition, HTML without download URL, HTTP 403/404, path error distinctions, local/indexed mismatches, and hash changes. The complete workspace run passed 125 tests with 0 failures and 2 ignored. Details are in `A6-R3-TEST-RESULTS.json`.

## External and maintainer evidence

The maintainer reports that the original source catalog was recovered and its copy verified with SHA256 `db8cc85ccb6e066e2ba82cf33c55c69237ac1afca74a24997d44d8c67a943814`, with schema version 1, 13 catalogs, 104 candidates, and 4 reports. These are recorded as maintainer-reported evidence only; this run did not read those production files or independently recompute their hashes.

The earlier maintainer report says the catalog view, Ollama connection, RAG search, and citations were visually checked. This run did not repeat those GUI checks. Intel/AMD discovery, selected source registration, and the repaired production registry were explicitly listed as pending and remain **NOT VERIFIED** here. No vendor portal was reached or claimed current. The reported Intel 403 remains restricted access; no bypass was attempted.

## Limitations

- Full functional separation into all requested source-management screens is incomplete.
- Taxonomy filters and multi-category assignment are not a complete generic classification system.
- Live portal tests, production data reconciliation, real UI source registration/download, and production database changes were not performed.
- Revision comparisons cannot determine order for all vendor schemes; ambiguous values remain unknown.
- This change did not modify the real library, production database, configured registries, or Torven repository.

## Final status

Automated A6-R3 regression gates: **PASS**. Live official-source and interactive checks: **NOT VERIFIED**. Overall A6-R3: **PARTIAL**.
