use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use studio_app::{CancellationToken, ScanConfig, StudioApplication};
use zip::{ZipWriter, write::SimpleFileOptions};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Sandbox(PathBuf);

impl Sandbox {
    fn new() -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "specweave-app-e2e-{}-{nonce}-{}",
            process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn make_zip(content: &[u8]) -> Vec<u8> {
    let mut archive = ZipWriter::new(Cursor::new(Vec::new()));
    archive
        .start_file("reference.md", SimpleFileOptions::default())
        .unwrap();
    archive.write_all(content).unwrap();
    archive.finish().unwrap().into_inner()
}

#[test]
fn application_services_cover_index_search_reference_revisions_and_archives() {
    let sandbox = Sandbox::new();
    let root = sandbox.path().join("library");
    fs::create_dir_all(&root).unwrap();
    let manual = root.join("cpu.md");
    fs::write(
        &manual,
        "# CPU control\nINVLPGB and x2APIC are synthetic fixture terms.",
    )
    .unwrap();
    fs::write(
        root.join("reference.zip"),
        make_zip(b"# Archive note\nSecure Boot test fixture."),
    )
    .unwrap();

    let database = sandbox.path().join("native.sqlite3");
    let application = StudioApplication::initialize(&database).unwrap();
    assert_eq!(application.statistics().unwrap().records, 0);

    let cache = sandbox.path().join("scan.json");
    let mut config = ScanConfig::new(&root, &cache);
    let mut progress = Vec::new();
    let first = application
        .index_library(
            &config,
            "test-library",
            &CancellationToken::default(),
            |item| progress.push(item),
        )
        .unwrap();
    assert_eq!(first.indexed, 2);
    assert!(first.failures.is_empty());
    assert!(
        progress
            .iter()
            .any(|item| item.phase == studio_app::IndexPhase::Scanning)
    );
    assert!(
        progress
            .iter()
            .any(|item| item.phase == studio_app::IndexPhase::Indexing)
    );

    let summary = application.statistics().unwrap();
    assert_eq!(summary.records, 2);
    assert_eq!(application.documents(100, 0).unwrap().len(), 2);
    assert_eq!(application.archives().unwrap()[0].documents, 1);

    let hits = application.search("INVLPGB", 10).unwrap();
    assert_eq!(hits.len(), 1);
    let hit = &hits[0];
    let view = application
        .resolve_label(&hit.stable_label)
        .unwrap()
        .unwrap();
    assert_eq!(view.metadata.sha256.as_deref(), hit.sha256.as_deref());
    assert_eq!(view.locator, hit.locator);
    assert_eq!(
        application.document(&hit.document_id).unwrap().unwrap().id,
        hit.document_id
    );
    assert_eq!(application.revisions(&hit.document_id).unwrap().len(), 1);
    assert_eq!(
        application
            .resolve_source_path(&hit.document_id, &root)
            .unwrap()
            .unwrap(),
        manual.canonicalize().unwrap()
    );

    fs::write(&manual, "# CPU control\nINVLPGB, x2APIC and revision two.").unwrap();
    config = ScanConfig::new(&root, &cache);
    let second = application
        .index_library(
            &config,
            "test-library",
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap();
    assert_eq!(second.indexed, 1);
    let revisions = application.revisions(&hit.document_id).unwrap();
    assert_eq!(revisions.len(), 2);
    assert_eq!(
        revisions
            .iter()
            .filter(|revision| revision.is_current)
            .count(),
        1
    );
    assert!(application.verify().unwrap().foreign_key_violations == 0);
}

#[test]
fn reconnect_clears_the_old_database_and_connection_errors_are_explicit() {
    let sandbox = Sandbox::new();
    let first_path = sandbox.path().join("first.sqlite3");
    let second_path = sandbox.path().join("second.sqlite3");
    let first = StudioApplication::initialize(&first_path).unwrap();
    assert_eq!(first.statistics().unwrap().records, 0);

    let mut session = StudioApplication::connect(&first_path).unwrap();
    StudioApplication::initialize(&second_path).unwrap();
    session.reconnect(&second_path).unwrap();
    assert_eq!(session.database_path().unwrap(), second_path.as_path());
    assert_eq!(session.statistics().unwrap().records, 0);
    assert!(session.search("anything", 5).unwrap().is_empty());

    let invalid = sandbox.path().join("not-a-database.sqlite3");
    assert!(session.reconnect(invalid).is_err());
    assert!(session.statistics().is_err());
    assert!(StudioApplication::default().statistics().is_err());
}

#[test]
fn cancelled_indexing_returns_an_error_without_partial_document_insertion() {
    let sandbox = Sandbox::new();
    let root = sandbox.path().join("library");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("cancel.md"), "synthetic cancellation test").unwrap();
    let application = StudioApplication::initialize(sandbox.path().join("cancel.sqlite3")).unwrap();
    let config = ScanConfig::new(&root, sandbox.path().join("cancel-cache.json"));
    let cancellation = CancellationToken::default();
    cancellation.cancel();
    assert!(
        application
            .index_library(&config, "cancel-library", &cancellation, |_| {})
            .is_err()
    );
    assert_eq!(application.statistics().unwrap().records, 0);
}
