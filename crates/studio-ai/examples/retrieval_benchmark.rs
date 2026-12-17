use std::{
    fs,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use studio_ai::{EmbeddingRecord, Namespace, SourceReference, SqliteVectorStore, VectorFilters};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    const DOCUMENTS: usize = 1024;
    const DIMENSIONS: usize = 16;
    const ROUNDS: usize = 60;
    let nonce = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = std::env::temp_dir().join(format!("specweave-a7-bench-{nonce}.sqlite3"));
    let mut store = SqliteVectorStore::open(&path)?;
    let records = (0..DOCUMENTS)
        .map(|index| {
            let category = index % DIMENSIONS;
            let mut vector = vec![0.0; DIMENSIONS];
            vector[category] = 1.0;
            EmbeddingRecord {
                reference: SourceReference {
                    source_ref: format!("fixture-{index:04}"),
                    stable_label: format!("fixture-label-{index:04}"),
                    namespace: Namespace::Documentation,
                    workspace_id: Some("synthetic-bench".into()),
                    document_id: Some(format!("doc-{index:04}")),
                    title: format!("Synthetic category {category}"),
                    producer: Some("Fixture".into()),
                    architecture: Some(format!("category-{category}")),
                    revision: Some("1".into()),
                    technology: Some(format!("category-{category}")),
                    source_refs: None,
                    document_sha256: Some(format!("{:064x}", index + 1)),
                    content_sha256: format!("{:064x}", index + 100_000),
                    path: format!("fixture/{index:04}.md"),
                    locator: "line:1-1".into(),
                    physical_page: None,
                    printed_page: None,
                    section: Some(format!("category-{category}")),
                    commit_sha: None,
                    line_start: Some(1),
                    line_end: Some(1),
                },
                text: format!("Synthetic retrieval fixture category {category}, document {index}."),
                embedding_model: "one-hot-fixture".into(),
                embedding_model_version: "1".into(),
                strategy_version: 1,
                vector,
            }
        })
        .collect::<Vec<_>>();
    let insert_start = Instant::now();
    store.upsert_batch(&records)?;
    let insert_elapsed = insert_start.elapsed();
    let mut durations = Vec::<Duration>::new();
    let mut correct = 0usize;
    let mut returned = 0usize;
    for round in 0..ROUNDS {
        let category = [0usize, 7, 14][round % 3];
        let mut query = vec![0.0; DIMENSIONS];
        query[category] = 1.0;
        let started = Instant::now();
        let results = store.search_exact(
            &query,
            "one-hot-fixture",
            "1",
            1,
            &VectorFilters {
                namespace: Some(Namespace::Documentation),
                workspace_id: Some("synthetic-bench".into()),
                ..VectorFilters::default()
            },
            5,
        )?;
        durations.push(started.elapsed());
        returned += results.len();
        correct += results
            .iter()
            .filter(|result| {
                result.record.reference.technology.as_deref()
                    == Some(&format!("category-{category}"))
            })
            .count();
    }
    durations.sort_unstable();
    let p50 = durations[durations.len() / 2];
    let p95 = durations[(durations.len() * 95 / 100).min(durations.len() - 1)];
    drop(store);
    let database_bytes = fs::metadata(&path)?.len();
    let _ = fs::remove_file(&path);
    let _ = fs::remove_file(format!("{}-wal", path.display()));
    let _ = fs::remove_file(format!("{}-shm", path.display()));
    println!("dataset_documents={DOCUMENTS}");
    println!("embedding_dimensions={DIMENSIONS}");
    println!("insert_ms={}", insert_elapsed.as_millis());
    println!("search_rounds={ROUNDS}");
    println!("search_p50_us={}", p50.as_micros());
    println!("search_p95_us={}", p95.as_micros());
    println!("precision_at_5={:.4}", correct as f64 / returned as f64);
    println!(
        "embedding_payload_bytes_estimate={}",
        DOCUMENTS * DIMENSIONS * 4
    );
    println!("database_bytes={database_bytes}");
    println!("memory_scope=embedding payload estimate only; process RSS not measured");
    Ok(())
}
