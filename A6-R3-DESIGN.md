# A6-R3 — Design and implementation boundary

Status: **PARTIAL; maintainer verification pending**. This document describes the local implementation completed on 2026-12-16. It does not claim that external publishers or production data were checked.

## Persistence and discovery

The discovery catalog and official-source registry remain separate versioned JSON stores. Catalog candidates record resource type, logical-document identity, alternate URLs, explicit exclusion, and provenance for metadata. A candidate is not a missing document solely because an HTML anchor exists. Quarantined/excluded candidates cannot be scheduled or acquired. Registration is explicit, and artifact selection is an explicit user action.

Catalog views group physical revisions under a logical candidate while preserving each revision and URL. Numeric revision tokens are compared numerically. Missing or nonnumeric/incomparable revisions remain unknown/ambiguous; lexical order is not used as a version proof. Distinct physical revisions are not deduplicated as the same document. SHA256 remains the binary identity check.

## Lifecycle reconciliation

`studio-app` exposes a caller-rooted reconciliation API over a filesystem scan, indexed database records, source records, and catalog evidence. It keeps availability, indexing, local hash state, update evidence, and authenticity evidence as separate fields. A file on disk does not imply indexed content; an indexed row does not imply a file remains present; neither establishes publisher authenticity or current revision.

The reconciliation function is read-only with respect to the library and database. A caller may choose a cache path for scanning. Automated tests use temporary directories and synthetic databases. This lot did not run reconciliation against the installed library or production database.

## Acquisition behavior

Download actions are enabled only for eligible downloadable resources and explicit user choice. HTML publication pages can be checked as partial evidence without pretending they are downloadable files. HTTP 401/403 is restricted access; 404/410 is missing at the checked URL. Redirect, TLS, domain, size, and address protections from the existing transport remain in force. No authentication or paywall bypass was added.

## Known incomplete areas

- The UI now scopes discovery to a selected catalog and groups revision candidates, but does not yet implement all separate dashboard, missing-documents, verification-issues, history, and advanced-configuration views requested for A6-R3.
- The taxonomy and candidate filtering are conservative but not a full multi-category hardware classification engine.
- Live publisher discovery, local registration via interactive UI, selected download, and post-download promotion were not tested in this environment.
- Non-numeric revision ordering, publisher authenticity, and technical currency remain unknown unless source evidence supplies a comparable value.
- The production registry repair is not run by the application tests; no production files were modified.
