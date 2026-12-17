use crate::AiError;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub const VECTOR_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Namespace {
    Documentation,
    Code,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SourceReference {
    pub source_ref: String,
    pub stable_label: String,
    pub namespace: Namespace,
    pub workspace_id: Option<String>,
    pub document_id: Option<String>,
    pub title: String,
    pub producer: Option<String>,
    pub architecture: Option<String>,
    pub revision: Option<String>,
    pub technology: Option<String>,
    pub source_refs: Option<HashSet<String>>,
    pub document_sha256: Option<String>,
    pub content_sha256: String,
    pub path: String,
    pub locator: String,
    pub physical_page: Option<u64>,
    pub printed_page: Option<String>,
    pub section: Option<String>,
    pub commit_sha: Option<String>,
    pub line_start: Option<u64>,
    pub line_end: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct EmbeddingDocument {
    pub reference: SourceReference,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct EmbeddingRecord {
    pub reference: SourceReference,
    pub text: String,
    pub embedding_model: String,
    pub embedding_model_version: String,
    pub strategy_version: u32,
    pub vector: Vec<f32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct VectorMatch {
    pub record: EmbeddingRecord,
    pub cosine_score: f32,
}

#[derive(Debug, Clone, Default)]
pub struct VectorFilters {
    pub namespace: Option<Namespace>,
    pub workspace_id: Option<String>,
    pub producer: Option<String>,
    pub architecture: Option<String>,
    pub revision: Option<String>,
    pub technology: Option<String>,
    pub source_refs: Option<HashSet<String>>,
    /// Only these exact source content hashes are current. None retains historical revisions.
    pub current_content: Option<HashMap<String, String>>,
}

pub struct SqliteVectorStore {
    path: PathBuf,
    connection: Connection,
}

impl SqliteVectorStore {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AiError> {
        let path = path.as_ref();
        if let Some(parent) = path
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        {
            fs::create_dir_all(parent).map_err(storage)?;
        }
        let mut connection = Connection::open(path).map_err(storage)?;
        connection
            .busy_timeout(Duration::from_secs(5))
            .map_err(storage)?;
        connection
            .pragma_update(None, "foreign_keys", "ON")
            .map_err(storage)?;
        connection
            .pragma_update(None, "journal_mode", "WAL")
            .map_err(storage)?;
        let version: u32 = connection
            .pragma_query_value(None, "user_version", |row| row.get(0))
            .map_err(storage)?;
        if version > VECTOR_SCHEMA_VERSION {
            return Err(AiError::Storage(format!(
                "vector schema {version} is newer than supported {VECTOR_SCHEMA_VERSION}"
            )));
        }
        if version == 0 {
            let transaction = connection.transaction().map_err(storage)?;
            transaction.execute_batch(
                "CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY, applied_at TEXT NOT NULL DEFAULT (datetime('now')), description TEXT NOT NULL);
                 CREATE TABLE embedding_models(embedding_model TEXT NOT NULL,embedding_model_version TEXT NOT NULL,strategy_version INTEGER NOT NULL,dimension INTEGER NOT NULL CHECK(dimension>0),PRIMARY KEY(embedding_model,embedding_model_version,strategy_version));
                 CREATE TABLE embedding_records(
                    source_ref TEXT NOT NULL,
                    content_sha256 TEXT NOT NULL,
                    embedding_model TEXT NOT NULL,
                    embedding_model_version TEXT NOT NULL,
                    strategy_version INTEGER NOT NULL,
                    dimension INTEGER NOT NULL CHECK(dimension>0),
                    vector BLOB NOT NULL,
                    reference_json TEXT NOT NULL,
                    text_content TEXT NOT NULL,
                    active INTEGER NOT NULL DEFAULT 1 CHECK(active IN (0,1)),
                    updated_at TEXT NOT NULL DEFAULT (datetime('now')),
                    PRIMARY KEY(source_ref,content_sha256,embedding_model,embedding_model_version,strategy_version)
                 );
                 CREATE INDEX embedding_records_model ON embedding_records(embedding_model,embedding_model_version,strategy_version);
                 CREATE INDEX embedding_records_workspace ON embedding_records(embedding_model,reference_json);
                 INSERT INTO schema_migrations(version,description) VALUES(1,'Initial local semantic vector store');
                 PRAGMA user_version=1;"
            ).map_err(storage)?;
            transaction.commit().map_err(storage)?;
        }
        Ok(Self {
            path: path.to_path_buf(),
            connection,
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn integrity_check(&self) -> Result<(), AiError> {
        let check: String = self
            .connection
            .query_row("PRAGMA integrity_check", [], |row| row.get(0))
            .map_err(storage)?;
        if check == "ok" {
            Ok(())
        } else {
            Err(AiError::Storage(format!("SQLite integrity check: {check}")))
        }
    }

    pub fn needs_embedding(
        &self,
        source_ref: &str,
        content_sha256: &str,
        model: &str,
        model_version: &str,
        strategy_version: u32,
    ) -> Result<bool, AiError> {
        let found: Option<i64> = self.connection.query_row(
            "SELECT 1 FROM embedding_records WHERE source_ref=?1 AND content_sha256=?2 AND embedding_model=?3 AND embedding_model_version=?4 AND strategy_version=?5 LIMIT 1",
            params![source_ref, content_sha256, model, model_version, strategy_version], |row| row.get(0)
        ).optional().map_err(storage)?;
        Ok(found.is_none())
    }

    pub fn upsert_batch(&mut self, records: &[EmbeddingRecord]) -> Result<(), AiError> {
        if records.is_empty() {
            return Ok(());
        }
        let dimensions = records[0].vector.len();
        if dimensions == 0 || dimensions > 65_536 {
            return Err(AiError::InvalidResponse(
                "embedding dimension is out of bounds".into(),
            ));
        }
        for record in records {
            if record.embedding_model != records[0].embedding_model
                || record.embedding_model_version != records[0].embedding_model_version
                || record.strategy_version != records[0].strategy_version
            {
                return Err(AiError::InvalidConfiguration(
                    "an embedding batch must use one model and strategy identity".into(),
                ));
            }
            if record.vector.len() != dimensions {
                return Err(AiError::DimensionMismatch {
                    expected: dimensions,
                    actual: record.vector.len(),
                });
            }
            if record.vector.iter().any(|value| !value.is_finite()) {
                return Err(AiError::InvalidResponse(
                    "embedding contains a non-finite value".into(),
                ));
            }
            if record.reference.content_sha256.len() != 64 {
                return Err(AiError::InvalidResponse(
                    "source content SHA256 is invalid".into(),
                ));
            }
        }
        let transaction = self.connection.transaction().map_err(storage)?;
        let model = &records[0];
        let model_dimension:Option<i64>=transaction.query_row(
            "SELECT dimension FROM embedding_models WHERE embedding_model=?1 AND embedding_model_version=?2 AND strategy_version=?3",
            params![model.embedding_model,model.embedding_model_version,model.strategy_version],|row|row.get(0)
        ).optional().map_err(storage)?;
        if let Some(expected) = model_dimension {
            let expected = usize::try_from(expected).map_err(storage)?;
            if expected != dimensions {
                return Err(AiError::DimensionMismatch {
                    expected,
                    actual: dimensions,
                });
            }
        } else {
            transaction.execute("INSERT INTO embedding_models(embedding_model,embedding_model_version,strategy_version,dimension) VALUES(?1,?2,?3,?4)",params![model.embedding_model,model.embedding_model_version,model.strategy_version,i64::try_from(dimensions).map_err(storage)?]).map_err(storage)?;
        }
        {
            let mut statement = transaction.prepare_cached(
                "INSERT INTO embedding_records(source_ref,content_sha256,embedding_model,embedding_model_version,strategy_version,dimension,vector,reference_json,text_content,active) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,1) ON CONFLICT(source_ref,content_sha256,embedding_model,embedding_model_version,strategy_version) DO UPDATE SET dimension=excluded.dimension,vector=excluded.vector,reference_json=excluded.reference_json,text_content=excluded.text_content,active=1,updated_at=datetime('now')"
            ).map_err(storage)?;
            for record in records {
                let reference = serde_json::to_string(&record.reference)
                    .map_err(|error| AiError::Storage(error.to_string()))?;
                transaction.execute(
                    "UPDATE embedding_records SET active=0 WHERE source_ref=?1 AND embedding_model=?2 AND embedding_model_version=?3 AND strategy_version=?4",
                    params![record.reference.source_ref,record.embedding_model,record.embedding_model_version,record.strategy_version],
                ).map_err(storage)?;
                statement
                    .execute(params![
                        record.reference.source_ref,
                        record.reference.content_sha256,
                        record.embedding_model,
                        record.embedding_model_version,
                        record.strategy_version,
                        i64::try_from(dimensions).map_err(storage)?,
                        encode_vector(&record.vector),
                        reference,
                        record.text,
                    ])
                    .map_err(storage)?;
            }
        }
        transaction.commit().map_err(storage)
    }

    pub fn search_exact(
        &self,
        query: &[f32],
        model: &str,
        model_version: &str,
        strategy_version: u32,
        filters: &VectorFilters,
        limit: usize,
    ) -> Result<Vec<VectorMatch>, AiError> {
        if query.is_empty() || query.len() > 65_536 || query.iter().any(|value| !value.is_finite())
        {
            return Err(AiError::InvalidResponse(
                "query embedding is invalid".into(),
            ));
        }
        let mut statement = self.connection.prepare(
                "SELECT dimension,vector,reference_json,text_content,embedding_model,embedding_model_version,strategy_version FROM embedding_records WHERE embedding_model=?1 AND embedding_model_version=?2 AND strategy_version=?3 AND active=1"
        ).map_err(storage)?;
        let rows = statement
            .query_map(params![model, model_version, strategy_version], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, Vec<u8>>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, u32>(6)?,
                ))
            })
            .map_err(storage)?;
        let mut matches = Vec::new();
        for row in rows {
            let (
                dimension,
                bytes,
                reference_json,
                text,
                embedding_model,
                embedding_model_version,
                stored_strategy,
            ) = row.map_err(storage)?;
            let dimension = usize::try_from(dimension).map_err(storage)?;
            if dimension != query.len() {
                return Err(AiError::DimensionMismatch {
                    expected: query.len(),
                    actual: dimension,
                });
            }
            let reference: SourceReference = serde_json::from_str(&reference_json)
                .map_err(|error| AiError::Storage(error.to_string()))?;
            if filters
                .namespace
                .is_some_and(|namespace| namespace != reference.namespace)
                || filters
                    .workspace_id
                    .as_deref()
                    .is_some_and(|value| reference.workspace_id.as_deref() != Some(value))
                || filters.producer.as_deref().is_some_and(|value| {
                    !reference
                        .producer
                        .as_deref()
                        .is_some_and(|actual| actual.eq_ignore_ascii_case(value))
                })
                || filters.architecture.as_deref().is_some_and(|value| {
                    !reference
                        .architecture
                        .as_deref()
                        .is_some_and(|actual| actual.eq_ignore_ascii_case(value))
                })
                || filters.revision.as_deref().is_some_and(|value| {
                    !reference
                        .revision
                        .as_deref()
                        .is_some_and(|actual| actual.eq_ignore_ascii_case(value))
                })
                || filters.technology.as_deref().is_some_and(|value| {
                    ![
                        Some(reference.architecture.as_deref().unwrap_or("")),
                        Some(reference.path.as_str()),
                        Some(reference.title.as_str()),
                    ]
                    .into_iter()
                    .flatten()
                    .any(|actual| {
                        actual
                            .to_ascii_lowercase()
                            .contains(&value.to_ascii_lowercase())
                    })
                })
                || filters
                    .source_refs
                    .as_ref()
                    .is_some_and(|refs| !refs.contains(&reference.source_ref))
            {
                continue;
            }
            if filters.current_content.as_ref().is_some_and(|current| {
                current.get(&reference.source_ref) != Some(&reference.content_sha256)
            }) {
                continue;
            }
            let vector = decode_vector(&bytes, dimension)?;
            let score = cosine_similarity(query, &vector)?;
            matches.push(VectorMatch {
                record: EmbeddingRecord {
                    reference,
                    text,
                    embedding_model,
                    embedding_model_version,
                    strategy_version: stored_strategy,
                    vector,
                },
                cosine_score: score,
            });
        }
        matches.sort_by(|left, right| right.cosine_score.total_cmp(&left.cosine_score));
        matches.truncate(limit.clamp(1, 1000));
        Ok(matches)
    }

    pub fn stale_count(
        &self,
        current: &HashMap<String, String>,
        model: &str,
        model_version: &str,
        strategy_version: u32,
        workspace_id: Option<&str>,
    ) -> Result<u64, AiError> {
        let mut statement = self.connection.prepare("SELECT source_ref,content_sha256,reference_json FROM embedding_records WHERE embedding_model=?1 AND embedding_model_version=?2 AND strategy_version=?3").map_err(storage)?;
        let rows = statement
            .query_map(params![model, model_version, strategy_version], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                ))
            })
            .map_err(storage)?;
        let mut stale = 0;
        for row in rows {
            let (source_ref, sha, reference_json) = row.map_err(storage)?;
            if let Some(workspace_id) = workspace_id {
                let reference: SourceReference =
                    serde_json::from_str(&reference_json).map_err(storage)?;
                if reference.workspace_id.as_deref() != Some(workspace_id) {
                    continue;
                }
            }
            if current.get(&source_ref) != Some(&sha) {
                stale += 1;
            }
        }
        Ok(stale)
    }
}

pub fn cosine_similarity(left: &[f32], right: &[f32]) -> Result<f32, AiError> {
    if left.len() != right.len() {
        return Err(AiError::DimensionMismatch {
            expected: left.len(),
            actual: right.len(),
        });
    }
    if left.is_empty() {
        return Err(AiError::InvalidResponse("cannot rank empty vectors".into()));
    }
    let mut dot = 0.0f64;
    let mut left_norm = 0.0f64;
    let mut right_norm = 0.0f64;
    for (a, b) in left.iter().zip(right) {
        if !a.is_finite() || !b.is_finite() {
            return Err(AiError::InvalidResponse(
                "vector contains non-finite values".into(),
            ));
        }
        dot += f64::from(*a) * f64::from(*b);
        left_norm += f64::from(*a) * f64::from(*a);
        right_norm += f64::from(*b) * f64::from(*b);
    }
    if left_norm == 0.0 || right_norm == 0.0 {
        return Ok(0.0);
    }
    Ok((dot / (left_norm.sqrt() * right_norm.sqrt())) as f32)
}

fn encode_vector(vector: &[f32]) -> Vec<u8> {
    vector
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect()
}

fn decode_vector(bytes: &[u8], dimension: usize) -> Result<Vec<f32>, AiError> {
    if bytes.len() != dimension.saturating_mul(4) {
        return Err(AiError::Storage(
            "stored vector byte length does not match dimension".into(),
        ));
    }
    let (chunks, remainder) = bytes.as_chunks::<4>();
    if !remainder.is_empty() {
        return Err(AiError::Storage("stored vector has a partial float".into()));
    }
    Ok(chunks
        .iter()
        .map(|part| f32::from_le_bytes(*part))
        .collect())
}

fn storage(error: impl std::fmt::Display) -> AiError {
    AiError::Storage(error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temp_db() -> PathBuf {
        std::env::temp_dir().join(format!(
            "specweave-vector-{}-{}.sqlite3",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }
    fn record(source_ref: &str, vector: Vec<f32>) -> EmbeddingRecord {
        EmbeddingRecord {
            reference: SourceReference {
                source_ref: source_ref.into(),
                stable_label: format!("label:{source_ref}"),
                namespace: Namespace::Documentation,
                workspace_id: None,
                document_id: Some("doc-a".into()),
                title: "fixture title".into(),
                producer: Some("Vendor".into()),
                architecture: Some("x86-64".into()),
                revision: Some("1".into()),
                technology: None,
                source_refs: None,
                document_sha256: Some("a".repeat(64)),
                content_sha256: "b".repeat(64),
                path: "manual.pdf".into(),
                locator: "page:2".into(),
                physical_page: Some(2),
                printed_page: None,
                section: Some("fixture".into()),
                commit_sha: None,
                line_start: None,
                line_end: None,
            },
            text: "synthetic content".into(),
            embedding_model: "embed-test".into(),
            embedding_model_version: "v1".into(),
            strategy_version: 1,
            vector,
        }
    }
    #[test]
    fn stores_reuses_filters_and_exactly_ranks_vectors() {
        let path = temp_db();
        let mut store = SqliteVectorStore::open(&path).unwrap();
        assert!(
            store
                .needs_embedding("source-1", &"b".repeat(64), "embed-test", "v1", 1)
                .unwrap()
        );
        store
            .upsert_batch(&[
                record("source-1", vec![1.0, 0.0]),
                record("source-2", vec![0.0, 1.0]),
            ])
            .unwrap();
        assert!(
            !store
                .needs_embedding("source-1", &"b".repeat(64), "embed-test", "v1", 1)
                .unwrap()
        );
        let results = store
            .search_exact(
                &[0.9, 0.1],
                "embed-test",
                "v1",
                1,
                &VectorFilters::default(),
                10,
            )
            .unwrap();
        assert_eq!(results[0].record.reference.source_ref, "source-1");
        let mut revised = record("source-1", vec![0.8, 0.2]);
        revised.reference.content_sha256 = "c".repeat(64);
        store.upsert_batch(&[revised]).unwrap();
        assert!(
            !store
                .needs_embedding("source-1", &"b".repeat(64), "embed-test", "v1", 1)
                .unwrap()
        );
        let active = store
            .search_exact(
                &[0.8, 0.2],
                "embed-test",
                "v1",
                1,
                &VectorFilters::default(),
                10,
            )
            .unwrap();
        assert_eq!(active.len(), 2);
        assert_eq!(
            active
                .iter()
                .find(|item| item.record.reference.source_ref == "source-1")
                .unwrap()
                .record
                .reference
                .content_sha256,
            "c".repeat(64)
        );
        let filtered = store
            .search_exact(
                &[0.9, 0.1],
                "embed-test",
                "v1",
                1,
                &VectorFilters {
                    producer: Some("other".into()),
                    ..VectorFilters::default()
                },
                10,
            )
            .unwrap();
        assert!(filtered.is_empty());
        store.integrity_check().unwrap();
        drop(store);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(format!("{}-wal", path.display()));
        let _ = fs::remove_file(format!("{}-shm", path.display()));
    }
    #[test]
    fn rejects_dimension_mismatch_and_non_finite_vectors() {
        let path = temp_db();
        let mut store = SqliteVectorStore::open(&path).unwrap();
        let mut entries = vec![record("one", vec![1.0, 0.0]), record("two", vec![1.0])];
        assert!(matches!(
            store.upsert_batch(&entries),
            Err(AiError::DimensionMismatch { .. })
        ));
        store
            .upsert_batch(&[record("one", vec![1.0, 0.0])])
            .unwrap();
        assert!(matches!(
            store.upsert_batch(&[record("different", vec![1.0, 0.0, 0.0])]),
            Err(AiError::DimensionMismatch {
                expected: 2,
                actual: 3
            })
        ));
        entries[0].vector[0] = f32::NAN;
        entries.truncate(1);
        assert!(store.upsert_batch(&entries).is_err());
        drop(store);
        let _ = fs::remove_file(&path);
        let _ = fs::remove_file(format!("{}-wal", path.display()));
        let _ = fs::remove_file(format!("{}-shm", path.display()));
    }
}
