# C2 library scale review and C3 wireframes

## C2 scale check

### Method

The measurements exercise the same source-grouping and local-match services used by the Sources/Library view. The harness is an ignored Release test, so the timings do not impose unstable thresholds on normal test runs. All records are generated in memory; no registry, database, library file, vendor site, or model is opened.

Reproduce the optimized measurements from the repository root:

```powershell
$env:SPECWEAVE_SCALE_COUNTS='10000,50000'
cargo +stable test --offline --locked --release --package studio-app benchmark_registered_library_grouping_and_matching_release -- --ignored --nocapture
```

The dataset uses 12 producer names, six technical categories, 48 device families, and two architectures. One fifth of logical documents has an alternate source/revision URL and a retained local historical revision. Every logical group also has a current source and a local indexed metadata record. One quarter of sources carry source-attested revision metadata; the rest remain unverified. Document IDs and synthetic hashes are unique and deterministic. The 10k and 50k runs contain respectively 12k/60k source rows, 12k/60k local revisions, and 10k/50k indexed metadata rows.

Measurements were taken on Windows with `rustc 1.99.1`, using Cargo's optimized Release profile. WMI denied CPU and memory inventory, so hardware details are unavailable. These are elapsed times from one local run, not acceptance thresholds.

| Logical docs | Grouping before | Per-group matching before | Grouping after | Indexed matching after | Matched |
| ---: | ---: | ---: | ---: | ---: | ---: |
| 10,000 | 583 ms | 1,032 ms | 43 ms | 10 ms | 10,000 |
| 50,000 | 19,073 ms | 134,540 ms | 256 ms | 73 ms | 50,000 |

The pre-change run was measured on base `5f4dd584262e7614b85cde078c81533c1ab9a7c4` before the shared indexes were introduced. The optimized run is emitted by the ignored test above. The original implementation scanned every historical revision for every group and scanned every indexed document for every group. The implementation now builds a source-to-revisions index once and builds publication-ID/hash indexes once for all groups. The UI shares that match result between summaries and visible detail rows. The optimized and reference matchers produce identical path results for 10,000 synthetic groups, including deduplication by path.

### Regression coverage

- 10,000 logical documents compare the indexed matcher against the previous reference matcher group by group.
- Synthetic groups retain their source IDs, both revision records, and four publication/download URLs.
- Incomparable revision labels remain ambiguous and do not produce a remote latest revision.
- Search/category/producer filters and page-window boundaries cover empty, first, final, and out-of-range pages.
- The ignored Release benchmark accepts `SPECWEAVE_SCALE_COUNTS`; it contains no timing assertion.

## C3 wireframe review

Open the static [wireframes](C3-WIREFRAMES.html) in a browser. They are low-fidelity proposals for maintainer review. No visual implementation or acceptance is implied by these files. Each area needs explicit maintainer approval before visual work begins.

### Shared interaction and state rules

- Keyboard order follows the visible hierarchy: global navigation, view toolbar, primary list/editor, detail panel, then secondary actions. Every control has a persistent visible focus indicator; Escape closes the topmost transient panel; Enter activates the focused primary action; shortcuts are shown beside actions.
- Body text targets at least 4.5:1 contrast, non-text boundaries at least 3:1, and color is never the only status cue. Main actions have a 44 px minimum target. UI, editor, and reader scaling are independent and tested from 100% through 200% without hiding controls.
- Each screen distinguishes empty, loading, error, complete, and recoverable states. Errors include a safe retry action and preserve prior user work.
- Evidence labels say `Verified`, `Unknown`, or `Ambiguous` in text. HTTPS reachability, ETag/Last-Modified, a local hash, and a source-attested revision remain separate facts; none alone authenticates the publisher.

### Maintainer acceptance checklist

1. Review the six page hierarchies and primary actions against current workflows.
2. Confirm the library row represents a logical document and that prior revisions remain in its details.
3. Confirm the terminal and Git controls remain visible while editing, and that shell startup failures have a retry path.
4. Confirm the reader wireframe gives a clear route between result, citation locator, PDF page, and text fallback.
5. Confirm assistant context and edits are previewed with source evidence before any file change.
6. Approve typography, contrast, target size, scaling, and keyboard order before C4 visual implementation.
