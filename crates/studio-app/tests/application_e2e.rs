use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    process,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};
use studio_ai::{
    AiError, DisclosureAuthorization, EMBEDDING_STRATEGY_VERSION, EmbeddingProvider,
    GenerationProvider, SqliteVectorStore,
};
use studio_app::{
    AcquisitionPolicy, CancellationToken, CatalogDiscoveryEvent, ContextPackOptions,
    HybridSearchOptions, MetadataProvenance, OfficialSource, ScanConfig, SemanticIndexOptions,
    SourceResourceKind, SourceScope, SourceStatus, StudioApplication, group_registered_sources,
    match_registered_local_documents,
};
use zip::{ZipWriter, write::SimpleFileOptions};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct FixtureAi;
impl EmbeddingProvider for FixtureAi {
    fn provider_id(&self) -> &str {
        "fixture"
    }
    fn model_id(&self) -> &str {
        "fixture-embed"
    }
    fn model_version(&self) -> &str {
        "fixture-v1"
    }
    fn context_window(&self) -> u32 {
        2048
    }
    fn embed_batch(
        &self,
        texts: &[String],
        _: DisclosureAuthorization,
        cancel: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        Ok(texts
            .iter()
            .map(|text| {
                if text.to_ascii_lowercase().contains("memory") {
                    vec![1.0, 0.0]
                } else {
                    vec![0.0, 1.0]
                }
            })
            .collect())
    }
}

struct CancellingAi;
impl EmbeddingProvider for CancellingAi {
    fn provider_id(&self) -> &str {
        "fixture-cancel"
    }
    fn model_id(&self) -> &str {
        "cancel-embed"
    }
    fn model_version(&self) -> &str {
        "fixture-v1"
    }
    fn context_window(&self) -> u32 {
        2048
    }
    fn embed_batch(
        &self,
        _: &[String],
        _: DisclosureAuthorization,
        cancel: &CancellationToken,
    ) -> Result<Vec<Vec<f32>>, AiError> {
        cancel.cancel();
        Err(AiError::Cancelled)
    }
}
impl GenerationProvider for FixtureAi {
    fn provider_id(&self) -> &str {
        "fixture"
    }
    fn model_id(&self) -> &str {
        "fixture-generative"
    }
    fn context_window(&self) -> u32 {
        2048
    }
    fn generate_stream(
        &self,
        _: &str,
        user: &str,
        _: DisclosureAuthorization,
        cancel: &CancellationToken,
        on_text: &mut dyn FnMut(&str),
    ) -> Result<(), AiError> {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled);
        }
        let id = if user.contains("SOURCE ctx-1") {
            "ctx-1"
        } else {
            "invalid"
        };
        on_text(&format!(
            "The fixture context says memory ordering matters. [[cite:{id}]]"
        ));
        Ok(())
    }
}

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
    let context = application
        .context_pack(
            "INVLPGB",
            &ContextPackOptions {
                max_results: 10,
                max_chars: 128,
                ..ContextPackOptions::default()
            },
        )
        .unwrap();
    assert_eq!(context.len(), 1);
    assert_eq!(context[0].document.sha256, hits[0].sha256);
    assert_eq!(context[0].label, hits[0].stable_label);
    assert_eq!(context[0].locator, hits[0].locator);
    assert_eq!(context[0].sha256, hits[0].sha256);
    assert!(context[0].excerpt.len() <= 128);
    let technology_filtered = application
        .context_pack(
            "INVLPGB",
            &ContextPackOptions {
                max_results: 10,
                max_chars: 128,
                technology: Some("md".into()),
                ..ContextPackOptions::default()
            },
        )
        .unwrap();
    assert_eq!(technology_filtered.len(), 1);
    let producer_filtered = application
        .context_pack(
            "INVLPGB",
            &ContextPackOptions {
                max_results: 10,
                max_chars: 128,
                producer: Some("unknown producer".into()),
                ..ContextPackOptions::default()
            },
        )
        .unwrap();
    assert!(producer_filtered.is_empty());
    let markdown_pack = application
        .context_pack_markdown(
            "INVLPGB",
            &ContextPackOptions {
                max_results: 10,
                max_chars: 128,
                ..ContextPackOptions::default()
            },
        )
        .unwrap();
    assert!(markdown_pack.contains(&context[0].label));
    assert!(markdown_pack.contains(context[0].sha256.as_deref().unwrap()));
    let hit = &hits[0];
    let historical_label = hit.stable_label.clone();
    let historical_hash = hit.sha256.clone();
    let library_reference = application
        .first_document_reference(&hit.document_id)
        .unwrap()
        .unwrap();
    assert_eq!(library_reference.stable_label, hit.stable_label);
    assert_eq!(library_reference.sha256, hit.sha256);
    assert_eq!(library_reference.revision, hit.revision);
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
    let historical_view = application
        .resolve_label(&historical_label)
        .unwrap()
        .unwrap();
    assert_eq!(historical_view.metadata.sha256, historical_hash);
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
fn registered_source_local_match_uses_database_hash_evidence() {
    let sandbox = Sandbox::new();
    let root = sandbox.path().join("library");
    fs::create_dir_all(&root).unwrap();
    let bytes = b"# Example CPU guide\nSynthetic fixture only.\n";
    fs::write(root.join("guide.md"), bytes).unwrap();
    let database = sandbox.path().join("sources.sqlite3");
    let application = StudioApplication::initialize(&database).unwrap();
    let config = ScanConfig::new(&root, sandbox.path().join("scan.json"));
    application
        .index_library(
            &config,
            "synthetic-source-test",
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap();
    let sha256 = Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    let source = OfficialSource {
        id: "synthetic-source".into(),
        producer: "Example Vendor".into(),
        document_title: Some("Example CPU Programming Guide".into()),
        resource_kind: SourceResourceKind::DownloadableDocument,
        quarantined: false,
        category: "CPU manuals".into(),
        architecture: "x86-64".into(),
        device_family: Some("Example 9".into()),
        version: None,
        expected_format: Some("md".into()),
        expected_sha256: None,
        metadata_provenance: [("producer".into(), MetadataProvenance::MaintainerEntered)]
            .into_iter()
            .collect(),
        evidence: Vec::new(),
        publication_url: "https://vendor.invalid/guide".into(),
        download_url: Some("https://vendor.invalid/guide.md".into()),
        document_id: None,
        revision: None,
        publication_date: None,
        sha256: Some(sha256),
        etag: None,
        last_modified: None,
        last_checked_unix: None,
        license: None,
        restrictions: None,
        auto_update_authorized: false,
        authenticity_status: SourceStatus::Unverified,
        update_status: SourceStatus::Unverified,
        scope: SourceScope::Library,
        last_error: None,
    };
    let groups = group_registered_sources(&[source], &[]);
    assert_eq!(groups.len(), 1);
    let matches = application
        .local_documents_for_source_groups(&groups)
        .unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].path, "guide.md");
    assert_eq!(
        match_registered_local_documents(&groups[0], &matches)
            .iter()
            .map(|document| document.path.as_str())
            .collect::<Vec<_>>(),
        vec!["guide.md"]
    );
}

#[test]
fn catalog_discovery_task_loads_local_index_and_reports_missing_catalog() {
    let sandbox = Sandbox::new();
    let database = sandbox.path().join("synthetic.sqlite3");
    StudioApplication::initialize(&database).unwrap();
    let registry = sandbox.path().join("catalogs.json");
    let task = StudioApplication::start_official_catalog_discovery(
        registry,
        "missing-synthetic-catalog",
        database,
        AcquisitionPolicy::default(),
    );
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    let mut phases = Vec::new();
    loop {
        match task.try_recv() {
            Ok(CatalogDiscoveryEvent::Progress(phase)) => phases.push(phase),
            Ok(CatalogDiscoveryEvent::Completed(Err(error))) => {
                assert!(error.contains("not found"));
                break;
            }
            Ok(event) => panic!("unexpected discovery result: {event:?}"),
            Err(std::sync::mpsc::TryRecvError::Empty) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            other => panic!("discovery did not complete as expected: {other:?}"),
        }
    }
    assert_eq!(
        phases,
        vec![studio_app::CatalogDiscoveryPhase::LoadingLocalIndex]
    );
}

#[test]
fn semantic_index_hybrid_retrieval_citations_and_workspace_filters_use_application_services() {
    let sandbox = Sandbox::new();
    let root = sandbox.path().join("library");
    fs::create_dir_all(&root).unwrap();
    fs::write(
        root.join("memory.md"),
        "# Memory ordering\nA synthetic fixture explains memory ordering and CPU visibility.",
    )
    .unwrap();
    let database = sandbox.path().join("native.sqlite3");
    let app = StudioApplication::initialize(&database).unwrap();
    let mut scan = ScanConfig::new(&root, sandbox.path().join("scan.json"));
    scan.max_text_bytes = 4096;
    app.index_library(
        &scan,
        "workspace-fixture",
        &CancellationToken::default(),
        |_| {},
    )
    .unwrap();
    let ai = FixtureAi;
    let authorization = DisclosureAuthorization::LocalOnly;
    let options = SemanticIndexOptions {
        embedding_model: "fixture-embed".into(),
        embedding_model_version: "fixture-v1".into(),
        strategy_version: EMBEDDING_STRATEGY_VERSION,
        batch_size: 8,
        library_id: None,
    };
    let mut vectors = SqliteVectorStore::open(sandbox.path().join("vectors.sqlite3")).unwrap();
    let first = app
        .index_semantic(
            &mut vectors,
            &ai,
            &options,
            authorization,
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap();
    assert!(first.indexed > 0);
    assert_eq!(first.reused, 0);
    let second = app
        .index_semantic(
            &mut vectors,
            &ai,
            &options,
            authorization,
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap();
    assert_eq!(second.indexed, 0);
    assert_eq!(second.reused, first.total);
    let status = app
        .semantic_index_status(
            &vectors,
            "fixture-embed",
            "fixture-v1",
            EMBEDDING_STRATEGY_VERSION,
            None,
        )
        .unwrap();
    assert_eq!(status.valid_embeddings, first.total);
    assert_eq!(status.missing_or_obsolete_embeddings, 0);
    assert!(status.vector_store_bytes > 0);
    let result = app
        .hybrid_rag_search(
            &vectors,
            &ai,
            "Explain memory ordering, CPU visibility",
            &HybridSearchOptions {
                workspace_id: Some("workspace-fixture".into()),
                max_results: 8,
                max_context_tokens: 256,
                reserved_output_tokens: 32,
                embedding_model_version: "fixture-v1".into(),
                strategy_version: EMBEDDING_STRATEGY_VERSION,
                ..Default::default()
            },
            authorization,
            &CancellationToken::default(),
        )
        .unwrap();
    assert!(!result.context.items.is_empty());
    assert_eq!(
        result.context.items[0].reference.workspace_id.as_deref(),
        Some("workspace-fixture")
    );
    let mut streamed = String::new();
    let answer = StudioApplication::generate_rag_answer(
        &ai,
        "Explain memory ordering",
        &result.context,
        authorization,
        &CancellationToken::default(),
        |part| streamed.push_str(part),
    )
    .unwrap();
    assert_eq!(streamed, answer.text);
    assert_eq!(answer.provider_id, "fixture");
    assert_eq!(answer.citations.len(), 1);
    assert!(answer.unknown_citation_ids.is_empty());
    let isolated = app
        .hybrid_rag_search(
            &vectors,
            &ai,
            "memory ordering",
            &HybridSearchOptions {
                workspace_id: Some("other-workspace".into()),
                max_results: 8,
                max_context_tokens: 256,
                reserved_output_tokens: 32,
                embedding_model_version: "fixture-v1".into(),
                strategy_version: EMBEDDING_STRATEGY_VERSION,
                ..Default::default()
            },
            authorization,
            &CancellationToken::default(),
        )
        .unwrap();
    assert!(isolated.context.items.is_empty());
}

#[test]
fn semantic_index_cancellation_is_checkpointed_and_resumes_without_losing_prior_batches() {
    let sandbox = Sandbox::new();
    let root = sandbox.path().join("library");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("one.txt"), "synthetic paragraph one").unwrap();
    fs::write(root.join("two.txt"), "synthetic paragraph two").unwrap();
    let database = sandbox.path().join("native.sqlite3");
    let app = StudioApplication::initialize(&database).unwrap();
    let scan = ScanConfig::new(&root, sandbox.path().join("scan.json"));
    app.index_library(
        &scan,
        "resume-workspace",
        &CancellationToken::default(),
        |_| {},
    )
    .unwrap();
    let mut vectors = SqliteVectorStore::open(sandbox.path().join("vectors.sqlite3")).unwrap();
    let cancel = CancellationToken::default();
    let stopped = app
        .index_semantic(
            &mut vectors,
            &CancellingAi,
            &SemanticIndexOptions {
                embedding_model: "cancel-embed".into(),
                embedding_model_version: "fixture-v1".into(),
                strategy_version: EMBEDDING_STRATEGY_VERSION,
                batch_size: 1,
                library_id: None,
            },
            DisclosureAuthorization::LocalOnly,
            &cancel,
            |_| {},
        )
        .unwrap();
    assert!(stopped.cancelled);
    assert_eq!(stopped.indexed, 0);
    let resumed = app
        .index_semantic(
            &mut vectors,
            &FixtureAi,
            &SemanticIndexOptions {
                embedding_model: "fixture-embed".into(),
                embedding_model_version: "fixture-v1".into(),
                strategy_version: EMBEDDING_STRATEGY_VERSION,
                batch_size: 1,
                library_id: None,
            },
            DisclosureAuthorization::LocalOnly,
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap();
    assert!(!resumed.cancelled);
    assert_eq!(resumed.indexed, resumed.total);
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

#[test]
fn library_audit_is_read_only_against_database_and_reports_hash_duplicates() {
    let sandbox = Sandbox::new();
    let root = sandbox.path().join("audit-library");
    fs::create_dir_all(&root).unwrap();
    fs::write(root.join("one.txt"), "same synthetic content").unwrap();
    fs::write(root.join("two.txt"), "same synthetic content").unwrap();
    let database = sandbox.path().join("audit.sqlite3");
    let application = StudioApplication::initialize(&database).unwrap();
    let before = fs::read(&database).unwrap();
    let report = application
        .audit_library(
            &ScanConfig::new(&root, sandbox.path().join("audit-cache.json")),
            &CancellationToken::default(),
        )
        .unwrap();
    let after = fs::read(&database).unwrap();
    assert_eq!(before, after);
    assert_eq!(report.scanned_files, 2);
    assert_eq!(report.unique_sha256, 1);
    assert_eq!(report.duplicate_groups.len(), 1);
    assert_eq!(report.not_indexed_in_database.len(), 2);
}

#[test]
fn workspace_indexing_keeps_code_and_docs_namespaces_distinct_and_resolves_lines() {
    let sandbox = Sandbox::new();
    let root = sandbox.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn memory_barrier() {}\n").unwrap();
    fs::write(
        root.join("README.md"),
        "Project design uses memory_barrier.\n",
    )
    .unwrap();
    let application =
        StudioApplication::initialize(sandbox.path().join("workspace.sqlite3")).unwrap();
    let config = ScanConfig::new(&root, sandbox.path().join("workspace-scan.json"));
    let report = application
        .index_workspace(
            "workspace-fixture",
            &config,
            &CancellationToken::default(),
            |_| {},
        )
        .unwrap();
    assert_eq!(report.indexed, 2);
    let results = application.search_all("memory_barrier", 10).unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(
        application.search_code("memory_barrier", 10).unwrap().len(),
        1
    );
    assert_eq!(application.search("memory_barrier", 10).unwrap().len(), 1);
    assert!(results.iter().any(|hit| hit.source_type == "SOURCE_CODE"));
    assert!(
        results.iter().any(|hit| {
            hit.source_type == "SOURCE_CODE" && hit.library_id == "workspace-fixture"
        })
    );
    assert!(
        results
            .iter()
            .any(|hit| hit.source_type == "SOURCE_DOCUMENT")
    );
    let sources = application.documents(20, 0).unwrap();
    assert!(sources.iter().any(|document| document.path == "src/lib.rs"
        && document.source_type.as_deref() == Some("SOURCE_CODE")));
    assert!(sources.iter().any(|document| document.path == "README.md"
        && document.source_type.as_deref() == Some("SOURCE_DOCUMENT")));
    for hit in results {
        let view = application
            .resolve_label(&hit.stable_label)
            .unwrap()
            .unwrap();
        assert_eq!(view.metadata.sha256, hit.sha256);
        if hit.source_type == "SOURCE_CODE" {
            assert!(view.locator.contains("#lines:"));
        } else {
            assert!(view.locator.contains("#text:"));
        }
    }
    let code_pack = application
        .context_pack(
            "memory_barrier",
            &ContextPackOptions {
                max_results: 10,
                max_chars: 256,
                workspace_id: Some("workspace-fixture".into()),
                ..ContextPackOptions::default()
            },
        )
        .unwrap();
    assert!(
        code_pack
            .iter()
            .any(|item| item.source_type == "SOURCE_CODE" && item.code_line_range.is_some())
    );
    let document_pack = application
        .context_pack(
            "memory_barrier",
            &ContextPackOptions {
                max_results: 10,
                max_chars: 256,
                namespace: studio_app::ContextNamespace::Documents,
                ..ContextPackOptions::default()
            },
        )
        .unwrap();
    assert!(!document_pack.is_empty());
    assert!(
        document_pack
            .iter()
            .all(|item| item.source_type == "SOURCE_DOCUMENT")
    );
    let isolated_code_pack = application
        .context_pack(
            "memory_barrier",
            &ContextPackOptions {
                max_results: 10,
                max_chars: 256,
                namespace: studio_app::ContextNamespace::Code,
                ..ContextPackOptions::default()
            },
        )
        .unwrap();
    assert!(!isolated_code_pack.is_empty());
    assert!(
        isolated_code_pack
            .iter()
            .all(|item| item.source_type == "SOURCE_CODE")
    );
    assert!(
        code_pack
            .iter()
            .all(|item| item.document.sha256 == item.sha256)
    );
    assert!(code_pack.iter().any(|item| item.code_line_range.is_some()));
    let code_markdown = application
        .context_pack_markdown(
            "memory_barrier",
            &ContextPackOptions {
                max_results: 10,
                max_chars: 256,
                workspace_id: Some("workspace-fixture".into()),
                ..ContextPackOptions::default()
            },
        )
        .unwrap();
    assert!(code_markdown.contains("Code lines:"));
}

#[test]
fn identical_relative_paths_in_two_workspaces_have_independent_document_ids() {
    let sandbox = Sandbox::new();
    let first_root = sandbox.path().join("project-a");
    let second_root = sandbox.path().join("project-b");
    fs::create_dir_all(first_root.join("src")).unwrap();
    fs::create_dir_all(second_root.join("src")).unwrap();
    fs::write(
        first_root.join("src/lib.rs"),
        "pub fn first_project_symbol() {}\n",
    )
    .unwrap();
    fs::write(
        second_root.join("src/lib.rs"),
        "pub fn second_project_symbol() {}\n",
    )
    .unwrap();
    let application =
        StudioApplication::initialize(sandbox.path().join("multi-workspace.sqlite3")).unwrap();
    for (name, root) in [("workspace-a", &first_root), ("workspace-b", &second_root)] {
        let config = ScanConfig::new(root, sandbox.path().join(format!("{name}.json")));
        let report = application
            .index_workspace(name, &config, &CancellationToken::default(), |_| {})
            .unwrap();
        assert_eq!(report.indexed, 1);
    }
    assert_eq!(application.statistics().unwrap().records, 2);
    let first = application.search_code("first_project_symbol", 10).unwrap();
    let second = application
        .search_code("second_project_symbol", 10)
        .unwrap();
    assert_eq!(first.len(), 1);
    assert_eq!(second.len(), 1);
    assert_ne!(first[0].document_id, second[0].document_id);
}

#[test]
fn application_opens_rust_toml_and_markdown_through_editor_service() {
    let sandbox = Sandbox::new();
    let root = sandbox.path().join("project");
    fs::create_dir_all(root.join("src")).unwrap();
    fs::write(root.join("src/lib.rs"), "pub fn sample() {}\n").unwrap();
    fs::write(root.join("Cargo.toml"), "[package]\nname = \"fixture\"\n").unwrap();
    fs::write(root.join("README.md"), "# Fixture\n\nText.\n").unwrap();
    let application = StudioApplication::default();
    for relative in ["src/lib.rs", "Cargo.toml", "README.md"] {
        let document = application
            .open_workspace_file(&root, Path::new(relative), ["target".into()], [], 4096)
            .unwrap();
        assert_eq!(document.relative_path, Path::new(relative));
        assert!(!document.is_read_only());
        assert!(!document.text.is_empty());
    }
}
