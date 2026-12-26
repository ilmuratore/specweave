use std::{
    cell::Cell,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use pretty_assertions::assert_eq;
use serde_json::json;
use sha2::{Digest as _, Sha256};
use specweave_docs::{
    HIGHLIGHT_END, HIGHLIGHT_START, Index, Library, Meaning, PdfEngine, SearchQuery, SourceKind,
    UpdateReport, llm::Rerank, tools, tools::ExtractHelp,
};
use tempfile::TempDir;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
const PDFIUM_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../target/pdfium");

/// PDFium allows one instance per process: dropping an instance shuts the library down.
static ENGINE: LazyLock<PdfEngine> = LazyLock::new(|| {
    PdfEngine::load(&[PathBuf::from(PDFIUM_DIR)])
        .expect("PDFium is required by these tests: run script/download-pdfium")
});

fn engine() -> &'static PdfEngine {
    &ENGINE
}

fn sha256(path: &Path) -> String {
    let bytes = std::fs::read(path).expect("reading fixture");
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

struct TestLibrary {
    directory: TempDir,
}

impl TestLibrary {
    fn new() -> Self {
        let directory = TempDir::new().expect("temporary directory");
        let library = Self { directory };
        library.write(
            "vendor/manual.pdf",
            &std::fs::read(format!("{FIXTURES}/manual.pdf")).expect("fixture"),
        );
        library.write(
            "vendor/plain.pdf",
            &std::fs::read(format!("{FIXTURES}/plain.pdf")).expect("fixture"),
        );
        library.write_catalog(&["manual", "plain"]);
        library.write(
            "torven/SOURCE.json",
            br#"{"repository": "ilmuratore/torven", "ref": "main", "commit": "b751f918c5aa94267231620208e5ab920bd3822c", "date": "2026-12-24T02:23:45+01:00"}"#,
        );
        library.write(
            "torven/docs/adr/ADR-9101.md",
            b"---\ncovers: [kernel]\n---\n# ADR-9101 Energia\n\nIntroduzione.\n\n## Decisione\n\nUsare HWP e CPPC per le frequenze.\n",
        );
        library.write(
            "torven/docs/INDEX.md",
            b"# Indice\n\nTutti i documenti di Torven.\n",
        );
        library.write("torven/docs/diagram.svg", b"<svg/>");
        library
    }

    fn root(&self) -> &Path {
        self.directory.path()
    }

    fn write(&self, relative: &str, content: &[u8]) {
        let path = self.root().join(relative);
        std::fs::create_dir_all(path.parent().expect("parent")).expect("creating directories");
        std::fs::write(path, content).expect("writing file");
    }

    fn write_catalog(&self, names: &[&str]) {
        let documents: Vec<_> = names
            .iter()
            .map(|name| {
                let path = format!("vendor/{name}.pdf");
                json!({
                    "id": format!("test-{name}"),
                    "title": format!("Test {name}"),
                    "revision": "001",
                    "path": path,
                    "sha256": sha256(&self.root().join(&path)),
                    "vendor": if *name == "manual" { "Intel" } else { "AMD" },
                    "set": "test",
                    "kind": "architecture-manual",
                    "relevance": "target",
                })
            })
            .collect();
        let catalog = json!({ "schema": 1, "name": "test", "documents": documents });
        self.write("catalog.json", catalog.to_string().as_bytes());
    }

    fn update(&self, index: &Index, engine: Option<&PdfEngine>) -> UpdateReport {
        let library = Library::load(self.root()).expect("loading library");
        index
            .update(&library, engine, &|| false, &mut |_| {})
            .expect("updating index")
    }
}

fn search(index: &Index, text: &str) -> Vec<(String, u32, String)> {
    index
        .search(&SearchQuery {
            text: text.into(),
            limit: 10,
            ..Default::default()
        })
        .expect("searching")
        .into_iter()
        .map(|hit| {
            let citation = hit.citation();
            (hit.key, hit.page, citation)
        })
        .collect()
}

#[test]
fn indexes_pdfs_and_mirrored_markdown_with_citations() {
    let library = TestLibrary::new();
    let index = Index::open_in_memory().expect("index");
    let engine = engine();
    assert_eq!(
        library.update(&index, Some(engine)),
        UpdateReport {
            indexed: 4,
            ..Default::default()
        }
    );

    assert_eq!(
        search(&index, "encrypted"),
        vec![(
            "test-manual".into(),
            2,
            "`test-manual` rev. 001 §12.11.1 (p. 2)".into()
        )]
    );
    assert_eq!(
        search(&index, "firma processore"),
        vec![(
            "test-manual".into(),
            3,
            "`test-manual` rev. 001 §12.11.1 (p. 3)".into()
        )]
    );
    assert_eq!(
        search(&index, "interrupt"),
        vec![(
            "test-plain".into(),
            1,
            "`test-plain` rev. 001 (p. 1)".into()
        )]
    );
    assert_eq!(
        search(&index, "CPPC frequenze"),
        vec![(
            "docs/adr/ADR-9101.md".into(),
            2,
            "`docs/adr/ADR-9101.md` §Decisione (torven b751f91)".into()
        )]
    );
    assert!(
        search(&index, "covers").is_empty(),
        "front matter is not indexed"
    );
    assert!(
        search(&index, "svg").is_empty(),
        "only Markdown is indexed from the mirror"
    );

    let hits = index
        .search(&SearchQuery {
            text: "microcode".into(),
            limit: 10,
            ..Default::default()
        })
        .expect("searching");
    assert!(
        hits[0]
            .snippet
            .contains(&format!("{HIGHLIGHT_START}microcode{HIGHLIGHT_END}"))
    );

    let document = index
        .document("docs/adr/ADR-9101.md")
        .expect("document")
        .expect("indexed");
    assert_eq!(document.title, "ADR-9101 Energia");
    assert_eq!(document.kind, SourceKind::Markdown);
    let page = index
        .page("test-manual", 2)
        .expect("page")
        .expect("page exists");
    assert_eq!(page.section.as_deref(), Some("12.11.1 Microcode Update"));
    assert!(page.text.contains("encrypted data"));
    let bookmarks: Vec<_> = index
        .bookmarks("test-manual")
        .expect("bookmarks")
        .into_iter()
        .map(|bookmark| (bookmark.title, bookmark.page, bookmark.level))
        .collect();
    assert_eq!(
        bookmarks,
        vec![
            ("1 Introduction".into(), 1, 1),
            ("12 Processor Management".into(), 2, 1),
            ("12.11.1 Microcode Update".into(), 2, 2),
        ]
    );
}

#[test]
fn filters_restrict_the_results() {
    let library = TestLibrary::new();
    let index = Index::open_in_memory().expect("index");
    library.update(&index, Some(engine()));
    let keys = |vendor: &str| -> Vec<String> {
        index
            .search(&SearchQuery {
                text: "page OR processor".into(),
                vendor: Some(vendor.into()),
                limit: 10,
                ..Default::default()
            })
            .expect("searching")
            .into_iter()
            .map(|hit| hit.key)
            .collect()
    };
    assert!(
        keys("Intel").is_empty(),
        "OR is matched as a word, not as an operator"
    );
    let processor = |vendor: &str| -> usize {
        index
            .search(&SearchQuery {
                text: "processor".into(),
                vendor: Some(vendor.into()),
                limit: 10,
                ..Default::default()
            })
            .expect("searching")
            .len()
    };
    assert_eq!(processor("Intel"), 2);
    assert_eq!(processor("AMD"), 0);

    let facets = index.facets().expect("facets");
    assert_eq!(facets.vendors, vec!["AMD", "Intel", "torven"]);
    assert_eq!(facets.sets, vec!["test"]);
    assert_eq!(
        facets.document_kinds,
        vec!["architecture-manual", "project-doc"]
    );
    assert_eq!(facets.relevances, vec!["target"]);
}

#[test]
fn updates_are_incremental() {
    let library = TestLibrary::new();
    let index = Index::open_in_memory().expect("index");
    let engine = engine();
    library.update(&index, Some(engine));
    assert_eq!(
        library.update(&index, Some(engine)),
        UpdateReport {
            unchanged: 4,
            ..Default::default()
        }
    );

    library.write(
        "torven/docs/INDEX.md",
        b"# Indice\n\nDocumenti aggiornati.\n",
    );
    library.write_catalog(&["manual"]);
    assert_eq!(
        library.update(&index, Some(engine)),
        UpdateReport {
            indexed: 1,
            unchanged: 2,
            removed: 1,
            ..Default::default()
        }
    );
    assert!(search(&index, "interrupt").is_empty());
    assert_eq!(search(&index, "aggiornati").len(), 1);
    assert_eq!(index.status().expect("status").documents, 3);
}

#[test]
fn unavailable_files_are_reported() {
    let library = TestLibrary::new();
    let index = Index::open_in_memory().expect("index");
    let engine = engine();
    library.update(&index, Some(engine));

    library.write(
        "vendor/manual.pdf",
        b"version https://git-lfs.github.com/spec/v1\noid sha256:abc\nsize 1855\n",
    );
    library.write("vendor/plain.pdf", b"%PDF-1.4 different content");
    let report = library.update(&index, Some(engine));
    assert_eq!(report.problems, 2);

    let status = index.status().expect("status");
    let problems: Vec<_> = status
        .problems
        .iter()
        .map(|(key, _)| key.as_str())
        .collect();
    assert_eq!(problems, vec!["test-manual", "test-plain"]);
    assert!(status.problems[0].1.contains("git lfs pull"));
    assert!(status.problems[1].1.contains("differs from the catalog"));
    assert_eq!(
        search(&index, "encrypted").len(),
        1,
        "an LFS pointer keeps the catalog revision indexed"
    );
    assert!(
        search(&index, "interrupt").is_empty(),
        "a different file is removed from the index"
    );

    std::fs::remove_file(library.root().join("vendor/manual.pdf")).expect("removing file");
    library.update(&index, Some(engine));
    assert!(
        index.status().expect("status").problems[0]
            .1
            .contains("missing")
    );
}

#[test]
fn without_pdfium_markdown_is_still_indexed() {
    let library = TestLibrary::new();
    let index = Index::open_in_memory().expect("index");
    let report = library.update(&index, None);
    assert_eq!((report.indexed, report.problems), (2, 2));
    assert_eq!(
        index.status().expect("status").problems[0].1,
        "PDFium is not available"
    );
}

#[test]
fn an_update_can_be_cancelled() {
    let library = TestLibrary::new();
    let index = Index::open_in_memory().expect("index");
    let loaded = Library::load(library.root()).expect("library");
    let calls = Cell::new(0);
    let report = index
        .update(
            &loaded,
            Some(engine()),
            &|| {
                calls.set(calls.get() + 1);
                calls.get() > 1
            },
            &mut |_| {},
        )
        .expect("updating");
    assert!(report.cancelled);
    assert_eq!(index.status().expect("status").documents, 0);
}

#[test]
fn the_index_persists_on_disk() {
    let library = TestLibrary::new();
    let path = library.root().join("index/docs.db");
    {
        let index = Index::open(&path).expect("index");
        library.update(&index, Some(engine()));
    }
    let reopened = Index::open(&path).expect("reopening");
    assert_eq!(reopened.status().expect("status").documents, 4);
}

#[test]
fn pages_render_at_the_requested_width() {
    let page = engine()
        .render(&Path::new(FIXTURES).join("manual.pdf"), 1, 306)
        .expect("rendering");
    assert_eq!((page.width, page.height), (306, 396));
    assert_eq!(page.bgra.len(), 306 * 396 * 4);
}

#[test]
fn invalid_catalogs_are_rejected() {
    let library = TestLibrary::new();
    let error = |catalog: serde_json::Value| {
        library.write("catalog.json", catalog.to_string().as_bytes());
        format!(
            "{:#}",
            Library::load(library.root()).expect_err("invalid catalog")
        )
    };
    let entry = |id: &str, path: &str| json!({ "id": id, "title": "t", "revision": "1", "path": path, "sha256": "00" });
    assert!(error(json!({ "schema": 2, "documents": [] })).contains("expected 1"));
    assert!(
        error(json!({ "schema": 1, "documents": [entry("a", "a.pdf"), entry("a", "b.pdf")] }))
            .contains("duplicate id a")
    );
    assert!(
        error(json!({ "schema": 1, "documents": [entry("a", "../outside.pdf")] }))
            .contains("inside the library")
    );
}

#[test]
fn the_mirror_of_any_project_is_found() {
    // A mirror without a repository takes its name from its folder.
    let other = tempfile::tempdir().expect("temporary directory");
    std::fs::write(
        other.path().join("catalog.json"),
        json!({ "schema": 1, "documents": [] }).to_string(),
    )
    .expect("catalog");
    std::fs::create_dir_all(other.path().join("atlas/docs")).expect("mirror");
    std::fs::write(
        other.path().join("atlas/SOURCE.json"),
        r#"{"commit": "0123456789abcdef", "date": "2026-12-26"}"#,
    )
    .expect("source");
    std::fs::write(
        other.path().join("atlas/docs/README.md"),
        "# Atlas\n\nText.\n",
    )
    .expect("document");
    let library = Library::load(other.path()).expect("library");
    let mirror = library.mirror().expect("mirror");
    assert_eq!(mirror.project, "atlas");
    let source = &library.sources()[0];
    assert_eq!(source.key, "docs/README.md");
    assert_eq!(source.revision, "atlas 0123456");
    assert_eq!(source.vendor.as_deref(), Some("atlas"));

    // Two mirrors in one library are refused.
    std::fs::create_dir_all(other.path().join("beta")).expect("second mirror");
    std::fs::write(
        other.path().join("beta/SOURCE.json"),
        r#"{"commit": "1", "date": "2026-12-26"}"#,
    )
    .expect("source");
    let error = Library::load(other.path()).expect_err("two mirrors");
    assert!(
        format!("{error:#}").contains("more than one documentation mirror: atlas, beta"),
        "{error:#}"
    );
}

#[test]
fn concurrent_pdf_operations_are_safe() {
    let manual = Path::new(FIXTURES).join("manual.pdf");
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                for _ in 0..10 {
                    let pdf = engine()
                        .extract(&manual, &|| false)
                        .expect("extracting")
                        .expect("not cancelled");
                    assert_eq!(pdf.pages.len(), 3);
                    engine().render(&manual, 2, 100).expect("rendering");
                }
            });
        }
    });
}

#[test]
fn agent_tools_return_citations_and_exact_text() {
    let library = TestLibrary::new();
    let index = Index::open_in_memory().expect("index");
    library.update(&index, Some(engine()));

    let results = tools::search(&index, "encrypted", None, None).expect("search");
    assert_eq!(
        results,
        "1. `test-manual` rev. 001 §12.11.1 (p. 2)\n   Test manual — id `test-manual`, page 2\n   12.11.1 Microcode Update A microcode update contains **encrypted** data.\n"
    );
    assert_eq!(
        tools::search(&index, "nothing-like-this", None, None).expect("search"),
        "No results for “nothing-like-this”."
    );

    let page = tools::read_page(&index, "test-manual", 2).expect("read page");
    assert!(page.starts_with("`test-manual` rev. 001 §12.11.1 (p. 2)\nTest manual\n\n"));
    assert!(page.contains("A microcode update contains encrypted data."));
    let section = tools::read_page(&index, "docs/adr/ADR-9101.md", 2).expect("read section");
    assert!(
        section.starts_with("`docs/adr/ADR-9101.md` §Decisione (torven b751f91)\nADR-9101 Energia")
    );

    let translation = tools::translation_request(&index, "test-manual", 2, tools::Language::German)
        .expect("translation request");
    assert!(
        translation.starts_with("Translate this page of the documentation library into German.\n")
    );
    assert!(translation.contains("Never translate names of registers"));
    assert!(
        translation.ends_with(&page),
        "the page follows the rules unchanged"
    );

    let missing = tools::read_page(&index, "unknown", 1).expect_err("unknown document");
    assert_eq!(
        missing.to_string(),
        "`unknown` is not in the documentation library"
    );
    let beyond = tools::read_page(&index, "test-manual", 9).expect_err("missing page");
    assert_eq!(
        beyond.to_string(),
        "`test-manual` has 3 pages; page 9 does not exist"
    );
}

#[test]
fn extracts_whole_tables_and_text_continued_across_pages() {
    let library = TestLibrary::new();
    library.write(
        "vendor/table.pdf",
        &std::fs::read(format!("{FIXTURES}/table.pdf")).expect("fixture"),
    );
    library.write_catalog(&["manual", "plain", "table"]);
    let index = Index::open_in_memory().expect("index");
    library.update(&index, Some(engine()));

    // The caption matches: the table comes whole, through its continuation on page 2, with
    // the running header left out and each passage cited under its own section.
    let table = tools::extract(
        &index,
        "update header fields",
        Some("AMD".into()),
        None,
        no_help(),
    )
    .expect("extract");
    assert_eq!(
        table,
        "Passages for “update header fields”, found and ordered by word matches only (no models), copied exactly from the library; table captions \
         and text continued across pages are included as context.\n\
         \n### `test-table` rev. 001 §9.1.1 (p. 1)\nTest table — id `test-table`, page 1\n\
         \n9.1.1 Update Header\n\
         \nThe header is 48 bytes and is followed by the update data.\n\
         \nTable 9-1. Update Header Fields\n\
         \nHeader Version 0 4 Version of the header.\n\
         \nUpdate Revision 4 4 Revision of the update.\n\
         \n### `test-table` rev. 001 §9.1.1 (p. 2)\nTest table — id `test-table`, page 2\n\
         \nTable 9-1. Update Header Fields (Contd.)\n\
         \nDate 8 4 Date of the update.\n\
         \nChecksum 12 4 Checksum of the update.\n\
         \n### `test-table` rev. 001 §9.1.2 (p. 2)\nTest table — id `test-table`, page 2\n\
         \nThe loader writes the address of the update data to the\n\
         \n### `test-table` rev. 001 §9.1.2 (p. 3)\nTest table — id `test-table`, page 3\n\
         \ntrigger register and reads back the revision.\n"
    );

    // A paragraph that does not end on its page comes with its continuation.
    let continued =
        tools::extract(&index, "loader writes address", None, None, no_help()).expect("extract");
    assert_eq!(
        continued,
        "Passages for “loader writes address”, found and ordered by word matches only (no models), copied exactly from the library; table captions \
         and text continued across pages are included as context.\n\
         \n### `test-table` rev. 001 §9.1.2 (p. 2)\nTest table — id `test-table`, page 2\n\
         \nThe loader writes the address of the update data to the\n\
         \n### `test-table` rev. 001 §9.1.2 (p. 3)\nTest table — id `test-table`, page 3\n\
         \ntrigger register and reads back the revision.\n"
    );

    // Documents of Torven give one paragraph per block.
    let markdown = tools::extract(&index, "HWP frequenze", None, None, no_help()).expect("extract");
    assert!(markdown.ends_with(
        "\n### `docs/adr/ADR-9101.md` §Decisione (torven b751f91)\n\
         ADR-9101 Energia — id `docs/adr/ADR-9101.md`, section 2\n\
         \nUsare HWP e CPPC per le frequenze.\n"
    ));
    assert_eq!(
        tools::extract(&index, "the of", None, None, no_help()).expect("extract"),
        "No passages for “the of”."
    );
}

/// Scores paragraphs by whether they contain a word, and records what it was asked.
struct FakeReranker {
    word: &'static str,
    documents: Vec<String>,
    fail: bool,
}

impl Rerank for FakeReranker {
    fn scores(&mut self, _query: &str, documents: &[String]) -> anyhow::Result<Vec<f32>> {
        self.documents = documents.to_vec();
        if self.fail {
            anyhow::bail!("llama-server exited");
        }
        Ok(documents
            .iter()
            .map(|document| {
                if document.contains(self.word) {
                    1.0
                } else {
                    0.0
                }
            })
            .collect())
    }
}

#[test]
fn the_reranker_orders_the_word_matches() {
    let library = TestLibrary::new();
    library.write(
        "vendor/table.pdf",
        &std::fs::read(format!("{FIXTURES}/table.pdf")).expect("fixture"),
    );
    library.write_catalog(&["manual", "plain", "table"]);
    let index = Index::open_in_memory().expect("index");
    library.update(&index, Some(engine()));

    // One paragraph is kept out of several word matches: the one the reranker scores best,
    // which it reads with the heading and caption it falls under.
    let mut reranker = FakeReranker {
        word: "Revision of the",
        documents: Vec::new(),
        fail: false,
    };
    let reranked = tools::extract(
        &index,
        "update",
        Some("AMD".into()),
        Some(1),
        ExtractHelp {
            reranker: Ok(&mut reranker),
            meaning: Err("no vectors".into()),
        },
    )
    .expect("extract");
    assert!(reranker.documents.len() > 1);
    assert!(reranker.documents.contains(
        &"9.1.1 Update Header\nTable 9-1. Update Header Fields\nUpdate Revision 4 4 Revision of the update."
            .to_string()
    ));
    assert!(reranked.starts_with(
        "Passages for “update”, found by words only (no vectors), ordered by the local reranker, copied exactly from the library;"
    ));
    assert!(reranked.contains("\nUpdate Revision 4 4 Revision of the update.\n"));
    assert!(!reranked.contains("The loader writes"));

    // A failing reranker leaves the word matches in their order, and says so.
    let mut failing = FakeReranker {
        word: "",
        documents: Vec::new(),
        fail: true,
    };
    let fallback = tools::extract(
        &index,
        "update",
        Some("AMD".into()),
        Some(1),
        ExtractHelp {
            reranker: Ok(&mut failing),
            meaning: Err("no vectors".into()),
        },
    )
    .expect("extract");
    assert!(fallback.starts_with(
        "Passages for “update”, found by words only (no vectors), ordered by word matches only (llama-server exited), copied exactly"
    ));
}

fn no_help() -> ExtractHelp<'static> {
    ExtractHelp {
        reranker: Err("no models".into()),
        meaning: Err("no models".into()),
    }
}

/// A vector that points one way for paragraphs about checksums and another way for the rest.
fn fake_vector(text: &str) -> Vec<i8> {
    let mut vector = vec![0; specweave_docs::llm::VECTOR_DIMENSIONS];
    vector[usize::from(!text.contains("Checksum"))] = 127;
    vector
}

#[test]
fn paragraphs_are_found_by_meaning() {
    let library = TestLibrary::new();
    library.write(
        "vendor/table.pdf",
        &std::fs::read(format!("{FIXTURES}/table.pdf")).expect("fixture"),
    );
    library.write_catalog(&["manual", "plain", "table"]);
    let index = Index::open_in_memory().expect("index");
    library.update(&index, Some(engine()));

    // A cancelled run stores nothing; the next one gives every paragraph a vector.
    let mut embed = |texts: &[String]| -> anyhow::Result<Vec<Vec<i8>>> {
        Ok(texts.iter().map(|text| fake_vector(text)).collect())
    };
    assert!(
        !index
            .embed_paragraphs("model-a", &mut embed, &|| true, &mut |_| {})
            .expect("embed")
    );
    assert_eq!(index.vector_progress("model-a").expect("progress").done, 0);
    let mut seen = Vec::new();
    assert!(
        index
            .embed_paragraphs("model-a", &mut embed, &|| false, &mut |progress| seen
                .push(progress))
            .expect("embed")
    );
    let progress = index.vector_progress("model-a").expect("progress");
    assert!(progress.total > 0);
    assert_eq!(progress.done, progress.total);
    assert_eq!(seen.last(), Some(&progress));

    // An unchanged set is not read again.
    let vectors = index
        .load_vectors("model-a", None)
        .expect("load")
        .expect("vectors");
    assert_eq!(vectors.len(), progress.total);
    assert!(
        index
            .load_vectors("model-a", Some(vectors.key()))
            .expect("load")
            .is_none()
    );

    // A question with no word of the manual finds the checksum row by meaning.
    let mut query = vec![0; specweave_docs::llm::VECTOR_DIMENSIONS];
    query[0] = 127;
    let found = tools::extract(
        &index,
        "somma di controllo",
        Some("AMD".into()),
        Some(1),
        ExtractHelp {
            reranker: Err("no reranker".into()),
            meaning: Ok(Meaning {
                vectors: &vectors,
                query,
            }),
        },
    )
    .expect("extract");
    assert!(found.starts_with(
        "Passages for “somma di controllo”, found by words and by meaning, ordered by word and meaning matches (no reranker), copied exactly"
    ));
    assert!(found.contains("\nChecksum 12 4 Checksum of the update.\n"));

    // Vectors of another model are removed before a new run.
    assert_eq!(index.vector_progress("model-b").expect("progress").done, 0);
    assert!(
        !index
            .embed_paragraphs("model-b", &mut embed, &|| true, &mut |_| {})
            .expect("embed")
    );
    assert_eq!(index.vector_progress("model-a").expect("progress").done, 0);
}
