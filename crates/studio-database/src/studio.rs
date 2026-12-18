use serde::Serialize;
use std::{collections::BTreeMap, fs::OpenOptions, path::Path};
use studio_core::{
    CancellationToken, DocumentMetadata, InventorySummary, Result, SearchHit, SourceCount,
    StudioError, stable_label,
};

use crate::{Database, backup_to};

pub const STUDIO_SCHEMA_VERSION: u64 = 1;

/// A native Studio database. Writes are available only through explicit methods;
/// migration reads the legacy file through a read-only SQLite URI attachment.
pub struct StudioStore {
    database: Database,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct MigrationCounts {
    pub documents: u64,
    pub revisions: u64,
    pub pages: u64,
    pub chunks: u64,
    pub labels: u64,
    pub indexed_chunks: u64,
    pub symbols: u64,
    pub blob_hashes: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DocumentRevision {
    pub id: String,
    pub revision: Option<String>,
    pub published: Option<String>,
    pub sha256: Option<String>,
    pub size_bytes: Option<u64>,
    pub title: String,
    pub status: Option<String>,
    pub is_current: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ArchiveSummary {
    pub format: String,
    pub documents: u64,
    pub bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MigrationProgress {
    pub phase: &'static str,
    pub completed: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexDocument {
    pub id: String,
    pub library_id: String,
    pub path: String,
    pub name: String,
    pub format: String,
    pub source_type: String,
    pub document_type: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub title: String,
    pub producer: Option<String>,
    pub revision: Option<String>,
    pub published: Option<String>,
    pub metadata_json: Option<String>,
    pub pages: Vec<IndexPage>,
    pub chunks: Vec<IndexChunk>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexPage {
    pub physical_page: Option<u64>,
    pub printed_page: Option<String>,
    pub section: Option<String>,
    pub locator: Option<String>,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexChunk {
    pub id: String,
    pub label: String,
    pub locator: String,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmbeddingChunk {
    pub source_ref: String,
    pub stable_label: String,
    pub library_id: String,
    pub source_type: String,
    pub document_id: String,
    pub title: String,
    pub producer: Option<String>,
    pub architecture: Option<String>,
    pub revision: Option<String>,
    pub document_sha256: Option<String>,
    pub path: String,
    pub locator: String,
    pub physical_page: Option<u64>,
    pub printed_page: Option<String>,
    pub section: Option<String>,
    pub text: String,
}

impl StudioStore {
    pub fn create_empty(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        if path.exists() {
            return Err(StudioError(format!(
                "Il database Studio esiste già: {}",
                path.display()
            )));
        }
        let parent = path
            .parent()
            .filter(|value| !value.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        drop(OpenOptions::new().write(true).create_new(true).open(path)?);
        let result = (|| {
            let database = Database::open_create(path)?;
            run(&database, "PRAGMA foreign_keys=ON")?;
            run(&database, "PRAGMA journal_mode=WAL")?;
            run(&database, "BEGIN IMMEDIATE")?;
            let outcome = (|| {
                for sql in SCHEMA_V1 {
                    run(&database, sql)?;
                }
                run(
                    &database,
                    "INSERT INTO schema_migrations(version,applied_at,description) VALUES(1,datetime('now'),'Initial native schema')",
                )?;
                run(&database, "PRAGMA user_version=1")?;
                Ok(())
            })();
            match outcome {
                Ok(()) => run(&database, "COMMIT")?,
                Err(error) => {
                    let _ = run(&database, "ROLLBACK");
                    return Err(error);
                }
            }
            drop(database);
            Self::open_read_write(path)
        })();
        if result.is_err() {
            let _ = std::fs::remove_file(path);
            let _ = std::fs::remove_file(format!("{}-wal", path.display()));
            let _ = std::fs::remove_file(format!("{}-shm", path.display()));
        }
        result
    }

    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let database = Database::open_read_only(path)?;
        Self::validate_schema(&database)?;
        Ok(Self { database })
    }

    pub fn open_read_write(path: impl AsRef<Path>) -> Result<Self> {
        let database = Database::open_read_write(path.as_ref())?;
        run(&database, "PRAGMA foreign_keys=ON")?;
        Self::validate_schema(&database)?;
        Ok(Self { database })
    }

    pub fn migrate_legacy(
        legacy_path: impl AsRef<Path>,
        destination: impl AsRef<Path>,
    ) -> Result<MigrationCounts> {
        Self::migrate_legacy_with_control(
            legacy_path,
            destination,
            &CancellationToken::default(),
            |_| {},
        )
    }

    pub fn migrate_legacy_with_control<F>(
        legacy_path: impl AsRef<Path>,
        destination: impl AsRef<Path>,
        cancellation: &CancellationToken,
        mut progress: F,
    ) -> Result<MigrationCounts>
    where
        F: FnMut(MigrationProgress),
    {
        let legacy_path = legacy_path.as_ref();
        let destination = destination.as_ref();
        if destination.exists() {
            return Err(StudioError(format!(
                "Il database Studio di destinazione esiste già: {}",
                destination.display()
            )));
        }
        let source = Database::open_read_only(legacy_path)?;
        if source.integrity_check()? != "ok" {
            return Err(StudioError(
                "La snapshot legacy non supera PRAGMA quick_check".into(),
            ));
        }
        if !source.legacy_fts5_available() {
            return Err(StudioError(
                "La snapshot legacy non espone una tabella FTS5 utilizzabile".into(),
            ));
        }

        let parent = destination
            .parent()
            .filter(|path| !path.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(destination)?;
        drop(file);

        let result = Self::migrate_into(legacy_path, destination, cancellation, &mut progress);
        if result.is_err() {
            let _ = std::fs::remove_file(destination);
            let _ = std::fs::remove_file(format!("{}-wal", destination.display()));
            let _ = std::fs::remove_file(format!("{}-shm", destination.display()));
        }
        if let Ok(ref expected) = result {
            let verification = (|| {
                let reopened = Self::open_read_only(destination)?;
                if reopened.foreign_key_violations()? != 0 || reopened.integrity_check()? != "ok" {
                    return Err(StudioError(
                        "Il database migrato non supera la verifica post-chiusura".into(),
                    ));
                }
                if &reopened.counts()? != expected {
                    return Err(StudioError(
                        "I conteggi del database riaperto differiscono dall'importazione".into(),
                    ));
                }
                Ok(())
            })();
            if let Err(error) = verification {
                let _ = std::fs::remove_file(destination);
                let _ = std::fs::remove_file(format!("{}-wal", destination.display()));
                let _ = std::fs::remove_file(format!("{}-shm", destination.display()));
                return Err(error);
            }
        }
        result
    }

    fn migrate_into<F>(
        legacy_path: &Path,
        destination: &Path,
        cancellation: &CancellationToken,
        progress: &mut F,
    ) -> Result<MigrationCounts>
    where
        F: FnMut(MigrationProgress),
    {
        let database = Database::open_create(destination)?;
        run(&database, "PRAGMA foreign_keys=ON")?;
        run(&database, "PRAGMA journal_mode=WAL")?;
        let version = database.query("PRAGMA user_version", &[])?[0]
            .number(0)
            .unwrap_or(0);
        if version != 0 {
            return Err(StudioError(format!(
                "Nuovo archivio con user_version inattesa: {version}"
            )));
        }

        run(&database, "BEGIN IMMEDIATE")?;
        let migrated = (|| {
            let total = SCHEMA_V1.len() + MIGRATE_LEGACY_V1.len() + 1;
            let mut completed = 0;
            for sql in SCHEMA_V1 {
                check_cancelled(cancellation)?;
                run(&database, sql)?;
                completed += 1;
                progress(MigrationProgress {
                    phase: "schema",
                    completed,
                    total,
                });
            }
            let uri = read_only_uri(legacy_path)?;
            database.query("ATTACH DATABASE ?1 AS legacy", &[&uri])?;
            for sql in MIGRATE_LEGACY_V1 {
                check_cancelled(cancellation)?;
                run(&database, sql)?;
                completed += 1;
                progress(MigrationProgress {
                    phase: "legacy_import",
                    completed,
                    total,
                });
            }
            check_cancelled(cancellation)?;
            run(
                &database,
                "INSERT INTO schema_migrations(version,applied_at,description) VALUES(1,datetime('now'),'Initial native schema and legacy import')",
            )?;
            run(&database, "PRAGMA user_version=1")?;
            completed += 1;
            progress(MigrationProgress {
                phase: "validation",
                completed,
                total,
            });
            let foreign_key_errors = database.query("PRAGMA foreign_key_check", &[])?;
            if !foreign_key_errors.is_empty() {
                return Err(StudioError(format!(
                    "La migrazione ha prodotto {} violazioni di chiave esterna",
                    foreign_key_errors.len()
                )));
            }
            let integrity = database.query("PRAGMA quick_check", &[])?;
            if integrity.first().and_then(|row| row.text(0)) != Some("ok") {
                return Err(StudioError(
                    "quick_check non è ok dopo la migrazione".into(),
                ));
            }
            counts(&database)
        })();

        match migrated {
            Ok(counts) => {
                if let Err(error) = run(&database, "COMMIT") {
                    let _ = run(&database, "ROLLBACK");
                    return Err(error);
                }
                drop(database);
                Ok(counts)
            }
            Err(error) => {
                let _ = run(&database, "ROLLBACK");
                Err(error)
            }
        }
    }

    pub fn schema_version(&self) -> Result<u64> {
        let rows = self.database.query("PRAGMA user_version", &[])?;
        Ok(rows.first().and_then(|row| row.number(0)).unwrap_or(0))
    }

    pub fn path(&self) -> &Path {
        self.database.path()
    }

    pub fn integrity_check(&self) -> Result<String> {
        let rows = self.database.query("PRAGMA integrity_check", &[])?;
        Ok(rows
            .first()
            .and_then(|row| row.text(0))
            .unwrap_or("UNKNOWN")
            .to_owned())
    }

    pub fn foreign_key_violations(&self) -> Result<u64> {
        Ok(self.database.query("PRAGMA foreign_key_check", &[])?.len() as u64)
    }

    pub fn counts(&self) -> Result<MigrationCounts> {
        counts(&self.database)
    }

    /// Statistics for the native Studio schema only.
    pub fn inventory_summary(&self) -> Result<InventorySummary> {
        let version = self.schema_version()?.to_string();
        let records = scalar_count(&self.database, "SELECT count(*) FROM documents")?;
        let pages = scalar_count(&self.database, "SELECT count(*) FROM document_pages")?;
        let chunks = scalar_count(&self.database, "SELECT count(*) FROM document_chunks")?;
        let grouped = self.database.query(
            "SELECT d.source_type,count(*),coalesce(sum(r.size_bytes),0) FROM documents d LEFT JOIN document_revisions r ON r.id=d.current_revision_id GROUP BY d.source_type ORDER BY d.source_type",
            &[],
        )?;
        let source_types: Vec<_> = grouped
            .iter()
            .map(|row| SourceCount {
                source_type: row.text(0).unwrap_or("UNKNOWN").to_owned(),
                count: row.number(1).unwrap_or(0),
                bytes: row.number(2).unwrap_or(0),
            })
            .collect();
        let technical_sources = source_types
            .iter()
            .find(|row| row.source_type == "SOURCE_DOCUMENT")
            .map_or(0, |row| row.count);
        let bytes = source_types
            .iter()
            .filter(|row| {
                matches!(
                    row.source_type.as_str(),
                    "SOURCE_DOCUMENT" | "SOURCE_METADATA"
                )
            })
            .map(|row| row.bytes)
            .sum();
        Ok(InventorySummary {
            schema_version: Some(version),
            sqlite_version: Database::sqlite_version(),
            database_read_only: self.database.is_read_only()? == Some(true),
            source_types,
            records,
            technical_sources,
            bytes,
            pages,
            chunks,
        })
    }

    /// Lists current document revisions with a bounded page size.
    pub fn list_documents(&self, limit: u64, offset: u64) -> Result<Vec<DocumentMetadata>> {
        let limit = limit.clamp(1, 1000).to_string();
        let offset = offset.to_string();
        let rows = self.database.query(
            "SELECT d.id,d.source_path,d.name,d.format,r.size_bytes,r.sha256,d.source_type,coalesce(r.title,d.name),coalesce(p.name,d.producer_raw,'UNKNOWN'),r.publication_id,r.revision,r.published,arch.name,dev.family,d.document_type,r.license,r.restrictions,r.status,r.metadata_json FROM documents d LEFT JOIN document_revisions r ON r.id=d.current_revision_id LEFT JOIN producers p ON p.id=coalesce(r.producer_id,d.producer_id) LEFT JOIN architectures arch ON arch.id=d.architecture_id LEFT JOIN devices dev ON dev.id=d.device_id ORDER BY coalesce(r.title,d.name),d.source_path LIMIT ?1 OFFSET ?2",
            &[&limit, &offset],
        )?;
        Ok(rows.iter().map(document_metadata_from_row).collect())
    }

    /// Returns current indexed documents that match explicit publication IDs or exact hashes.
    pub fn documents_matching_source_evidence(
        &self,
        publication_ids: &[String],
        sha256_hashes: &[String],
    ) -> Result<Vec<DocumentMetadata>> {
        const SELECT: &str = "SELECT d.id,d.source_path,d.name,d.format,r.size_bytes,r.sha256,d.source_type,coalesce(r.title,d.name),coalesce(p.name,d.producer_raw,'UNKNOWN'),r.publication_id,r.revision,r.published,arch.name,dev.family,d.document_type,r.license,r.restrictions,r.status,r.metadata_json FROM documents d LEFT JOIN document_revisions r ON r.id=d.current_revision_id LEFT JOIN producers p ON p.id=coalesce(r.producer_id,d.producer_id) LEFT JOIN architectures arch ON arch.id=d.architecture_id LEFT JOIN devices dev ON dev.id=d.device_id";
        let mut documents = BTreeMap::new();
        let publication_ids = publication_ids
            .iter()
            .filter(|value| !value.trim().is_empty())
            .collect::<Vec<_>>();
        for chunk in publication_ids.chunks(400) {
            let placeholders = (1..=chunk.len())
                .map(|index| format!("?{index}"))
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!("{SELECT} WHERE r.publication_id IN ({placeholders})");
            let parameters = chunk.iter().map(|value| value.as_str()).collect::<Vec<_>>();
            for row in self.database.query(&sql, &parameters)? {
                let document = document_metadata_from_row(&row);
                documents.insert(document.path.clone(), document);
            }
        }
        let hashes = sha256_hashes
            .iter()
            .filter(|value| value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .collect::<Vec<_>>();
        for chunk in hashes.chunks(400) {
            let placeholders = (1..=chunk.len())
                .map(|index| format!("?{index}"))
                .collect::<Vec<_>>()
                .join(",");
            let sql = format!("{SELECT} WHERE r.sha256 IN ({placeholders})");
            let parameters = chunk.iter().map(|value| value.as_str()).collect::<Vec<_>>();
            for row in self.database.query(&sql, &parameters)? {
                let document = document_metadata_from_row(&row);
                documents.insert(document.path.clone(), document);
            }
        }
        Ok(documents.into_values().collect())
    }

    /// Returns indexed source chunks for explicit semantic indexing, preserving their source locators.
    pub fn list_embedding_chunks(
        &self,
        limit: u64,
        offset: u64,
        library_id: Option<&str>,
    ) -> Result<Vec<EmbeddingChunk>> {
        let limit = limit.clamp(1, 1000).to_string();
        let offset = offset.to_string();
        let library = library_id.unwrap_or("");
        let rows = self.database.query(
            "SELECT c.id,l.label,d.library_id,d.source_type,d.id,coalesce(r.title,d.name),coalesce(p.name,d.producer_raw),arch.name,r.revision,r.sha256,d.source_path,c.locator,pg.page_physical,pg.page_printed,pg.section,c.text FROM document_chunks c JOIN documents d ON d.id=c.document_id JOIN document_revisions r ON r.id=c.revision_id AND d.current_revision_id=r.id JOIN labels l ON l.chunk_id=c.id LEFT JOIN producers p ON p.id=coalesce(r.producer_id,d.producer_id) LEFT JOIN architectures arch ON arch.id=d.architecture_id LEFT JOIN document_pages pg ON pg.revision_id=c.revision_id AND pg.locator=c.locator WHERE c.text IS NOT NULL AND (?3='' OR d.library_id=?3) GROUP BY c.id ORDER BY d.id,c.ordinal,c.id LIMIT ?1 OFFSET ?2",
            &[&limit,&offset,library],
        )?;
        Ok(rows
            .iter()
            .map(|row| EmbeddingChunk {
                source_ref: studio_core::stable_label(
                    row.text(4).unwrap_or_default(),
                    row.text(11).unwrap_or_default(),
                    row.text(1).unwrap_or_default(),
                ),
                stable_label: studio_core::stable_label(
                    row.text(4).unwrap_or_default(),
                    row.text(11).unwrap_or_default(),
                    row.text(1).unwrap_or_default(),
                ),
                library_id: row.text(2).unwrap_or_default().to_owned(),
                source_type: row.text(3).unwrap_or("UNKNOWN").to_owned(),
                document_id: row.text(4).unwrap_or_default().to_owned(),
                title: row.text(5).unwrap_or_default().to_owned(),
                producer: row.text(6).map(str::to_owned),
                architecture: row.text(7).map(str::to_owned),
                revision: row.text(8).map(str::to_owned),
                document_sha256: row.text(9).map(str::to_owned),
                path: row.text(10).unwrap_or_default().to_owned(),
                locator: row.text(11).unwrap_or_default().to_owned(),
                physical_page: row.number(12),
                printed_page: row.text(13).map(str::to_owned),
                section: row.text(14).map(str::to_owned),
                text: row.text(15).unwrap_or_default().to_owned(),
            })
            .collect())
    }

    /// Returns neighboring chunks from the same document revision, never crossing a revision
    /// boundary. Bounds are clamped to keep context expansion small and predictable.
    pub fn adjacent_embedding_chunks(
        &self,
        stable_label: &str,
        before: u64,
        after: u64,
        library_id: Option<&str>,
    ) -> Result<Vec<EmbeddingChunk>> {
        let library = library_id.unwrap_or("");
        let mut center = self.database.query(
            "SELECT c.document_id,c.revision_id,c.ordinal,l.label,c.locator FROM document_chunks c JOIN labels l ON l.chunk_id=c.id JOIN documents d ON d.id=c.document_id WHERE l.label=?1 AND (?2='' OR d.library_id=?2) LIMIT 1",
            &[stable_label, library],
        )?;
        if center.is_empty()
            && let Some((document_id, suffix)) = stable_label
                .strip_prefix("sw:")
                .and_then(|value| value.split_once(':'))
            && let Some((locator, _offset)) = suffix.rsplit_once(':')
        {
            let candidates = self.database.query(
                "SELECT c.document_id,c.revision_id,c.ordinal,l.label,c.locator FROM document_chunks c JOIN labels l ON l.chunk_id=c.id JOIN documents d ON d.id=c.document_id WHERE c.document_id=?1 AND replace(c.locator,' ','_')=?2 AND (?3='' OR d.library_id=?3)",
                &[document_id, locator, library],
            )?;
            center = candidates
                .into_iter()
                .filter(|row| {
                    studio_core::stable_label(
                        row.text(0).unwrap_or_default(),
                        row.text(4).unwrap_or_default(),
                        row.text(3).unwrap_or_default(),
                    ) == stable_label
                })
                .collect();
        }
        let Some(row) = center.first() else {
            return Ok(Vec::new());
        };
        let document_id = row.text(0).unwrap_or_default();
        let revision_id = row.text(1).unwrap_or_default();
        let ordinal = row.number(2).unwrap_or(0);
        let first = ordinal.saturating_sub(before.min(5)).to_string();
        let last = ordinal.saturating_add(after.min(5)).to_string();
        let rows = self.database.query(
            "SELECT c.id,l.label,d.library_id,d.source_type,d.id,coalesce(r.title,d.name),coalesce(p.name,d.producer_raw),arch.name,r.revision,r.sha256,d.source_path,c.locator,pg.page_physical,pg.page_printed,pg.section,c.text FROM document_chunks c JOIN documents d ON d.id=c.document_id JOIN document_revisions r ON r.id=c.revision_id AND d.current_revision_id=r.id JOIN labels l ON l.chunk_id=c.id LEFT JOIN producers p ON p.id=coalesce(r.producer_id,d.producer_id) LEFT JOIN architectures arch ON arch.id=d.architecture_id LEFT JOIN document_pages pg ON pg.revision_id=c.revision_id AND pg.locator=c.locator WHERE c.document_id=?1 AND c.revision_id=?2 AND c.ordinal BETWEEN ?3 AND ?4 AND c.text IS NOT NULL AND (?5='' OR d.library_id=?5) GROUP BY c.id ORDER BY c.ordinal,c.id",
            &[document_id, revision_id, &first, &last, library],
        )?;
        Ok(rows
            .iter()
            .map(|row| {
                let document_id = row.text(4).unwrap_or_default();
                let locator = row.text(11).unwrap_or_default();
                let label = row.text(1).unwrap_or_default();
                EmbeddingChunk {
                    source_ref: studio_core::stable_label(document_id, locator, label),
                    stable_label: studio_core::stable_label(document_id, locator, label),
                    library_id: row.text(2).unwrap_or_default().to_owned(),
                    source_type: row.text(3).unwrap_or("UNKNOWN").to_owned(),
                    document_id: document_id.to_owned(),
                    title: row.text(5).unwrap_or_default().to_owned(),
                    producer: row.text(6).map(str::to_owned),
                    architecture: row.text(7).map(str::to_owned),
                    revision: row.text(8).map(str::to_owned),
                    document_sha256: row.text(9).map(str::to_owned),
                    path: row.text(10).unwrap_or_default().to_owned(),
                    locator: locator.to_owned(),
                    physical_page: row.number(12),
                    printed_page: row.text(13).map(str::to_owned),
                    section: row.text(14).map(str::to_owned),
                    text: row.text(15).unwrap_or_default().to_owned(),
                }
            })
            .collect())
    }

    pub fn count_embedding_chunks(&self, library_id: Option<&str>) -> Result<u64> {
        let library = library_id.unwrap_or("");
        let rows = self.database.query(
            "SELECT count(*) FROM document_chunks c JOIN documents d ON d.id=c.document_id JOIN document_revisions r ON r.id=c.revision_id AND d.current_revision_id=r.id WHERE c.text IS NOT NULL AND (?1='' OR d.library_id=?1)",
            &[library],
        )?;
        Ok(rows.first().and_then(|row| row.number(0)).unwrap_or(0))
    }

    /// Retrieves metadata by stable document ID or library-relative source path.
    pub fn document(&self, reference: &str) -> Result<Option<DocumentMetadata>> {
        let rows = self.database.query(
            "SELECT d.id,d.source_path,d.name,d.format,r.size_bytes,r.sha256,d.source_type,coalesce(r.title,d.name),coalesce(p.name,d.producer_raw,'UNKNOWN'),r.publication_id,r.revision,r.published,arch.name,dev.family,d.document_type,r.license,r.restrictions,r.status,r.metadata_json FROM documents d LEFT JOIN document_revisions r ON r.id=d.current_revision_id LEFT JOIN producers p ON p.id=coalesce(r.producer_id,d.producer_id) LEFT JOIN architectures arch ON arch.id=d.architecture_id LEFT JOIN devices dev ON dev.id=d.device_id WHERE d.id=?1 OR d.source_path=?1 LIMIT 1",
            &[reference],
        )?;
        Ok(rows.first().map(document_metadata_from_row))
    }

    /// Returns the first indexed reference for a document's current revision.
    pub fn first_document_reference(&self, document_id: &str) -> Result<Option<SearchHit>> {
        let rows = self.database.query(
            "SELECT l.label,d.id,coalesce(r.title,d.name),coalesce(p.name,d.producer_raw,'UNKNOWN'),r.revision,d.source_path,c.locator,substr(coalesce(c.text,''),1,600),r.sha256,d.source_type,d.library_id FROM documents d JOIN document_revisions r ON r.id=d.current_revision_id JOIN document_chunks c ON c.document_id=d.id AND c.revision_id=r.id JOIN labels l ON l.chunk_id=c.id LEFT JOIN producers p ON p.id=coalesce(r.producer_id,d.producer_id) WHERE d.id=?1 ORDER BY c.ordinal,l.label LIMIT 1",
            &[document_id],
        )?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let id = row.text(1).unwrap_or_default().to_owned();
        let label = row.text(0).unwrap_or_default().to_owned();
        let locator = row.text(6).unwrap_or_default().to_owned();
        Ok(Some(SearchHit {
            stable_label: stable_label(&id, &locator, &label),
            stored_label: label,
            document_id: id,
            title: row.text(2).unwrap_or_default().to_owned(),
            producer: row.text(3).unwrap_or("UNKNOWN").to_owned(),
            revision: row.text(4).map(str::to_owned),
            path: row.text(5).unwrap_or_default().to_owned(),
            locator,
            snippet: row.text(7).unwrap_or_default().to_owned(),
            sha256: row.text(8).map(str::to_owned),
            source_type: row.text(9).unwrap_or("UNKNOWN").to_owned(),
            library_id: row.text(10).unwrap_or_default().to_owned(),
        }))
    }

    pub fn revisions(&self, document_id: &str) -> Result<Vec<DocumentRevision>> {
        let rows = self.database.query(
            "SELECT r.id,r.revision,r.published,r.sha256,r.size_bytes,coalesce(r.title,d.name),r.status,CASE WHEN r.id=d.current_revision_id THEN 1 ELSE 0 END FROM document_revisions r JOIN documents d ON d.id=r.document_id WHERE d.id=?1 ORDER BY r.updated_at DESC,r.id DESC",
            &[document_id],
        )?;
        Ok(rows
            .iter()
            .map(|row| DocumentRevision {
                id: row.text(0).unwrap_or_default().to_owned(),
                revision: row.text(1).map(str::to_owned),
                published: row.text(2).map(str::to_owned),
                sha256: row.text(3).map(str::to_owned),
                size_bytes: row.number(4),
                title: row.text(5).unwrap_or_default().to_owned(),
                status: row.text(6).map(str::to_owned),
                is_current: row.number(7) == Some(1),
            })
            .collect())
    }

    pub fn archives(&self) -> Result<Vec<ArchiveSummary>> {
        let rows = self.database.query(
            "SELECT lower(d.format),count(*),coalesce(sum(r.size_bytes),0) FROM documents d LEFT JOIN document_revisions r ON r.id=d.current_revision_id WHERE lower(d.format) IN ('zip','7z','rar','tar','gz','bz2','xz') GROUP BY lower(d.format) ORDER BY lower(d.format)",
            &[],
        )?;
        Ok(rows
            .iter()
            .map(|row| ArchiveSummary {
                format: row.text(0).unwrap_or("UNKNOWN").to_owned(),
                documents: row.number(1).unwrap_or(0),
                bytes: row.number(2).unwrap_or(0),
            })
            .collect())
    }

    /// Resolves an indexed relative path only when its canonical target stays inside the library root.
    pub fn resolve_source_path(
        &self,
        reference: &str,
        library_root: &Path,
    ) -> Result<Option<std::path::PathBuf>> {
        let Some(document) = self.document(reference)? else {
            return Ok(None);
        };
        let root = library_root.canonicalize()?;
        let relative = Path::new(&document.path);
        if relative.is_absolute()
            || relative.components().any(|component| {
                matches!(
                    component,
                    std::path::Component::ParentDir
                        | std::path::Component::RootDir
                        | std::path::Component::Prefix(_)
                )
            })
        {
            return Err(StudioError(
                "Percorso documento non relativo o non sicuro".into(),
            ));
        }
        let resolved = root.join(relative).canonicalize()?;
        if !resolved.starts_with(&root) {
            return Err(StudioError(
                "Il documento risolto esce dalla radice della biblioteca".into(),
            ));
        }
        Ok(Some(resolved))
    }

    pub fn search(&self, terms: &str, limit: u64) -> Result<Vec<SearchHit>> {
        self.search_source_type(terms, limit, "SOURCE_DOCUMENT")
    }

    pub fn search_cancellable(
        &mut self,
        terms: &str,
        limit: u64,
        cancellation: &CancellationToken,
    ) -> Result<Vec<SearchHit>> {
        self.search_source_type_cancellable(terms, limit, "SOURCE_DOCUMENT", cancellation)
    }

    pub fn search_code(&self, terms: &str, limit: u64) -> Result<Vec<SearchHit>> {
        self.search_source_type(terms, limit, "SOURCE_CODE")
    }

    pub fn search_code_cancellable(
        &mut self,
        terms: &str,
        limit: u64,
        cancellation: &CancellationToken,
    ) -> Result<Vec<SearchHit>> {
        self.search_source_type_cancellable(terms, limit, "SOURCE_CODE", cancellation)
    }

    fn search_source_type(
        &self,
        terms: &str,
        limit: u64,
        source_type: &str,
    ) -> Result<Vec<SearchHit>> {
        let limit = limit.clamp(1, 1000).to_string();
        let rows = self.database.query(
            "SELECT f.label,d.id,r.title,coalesce(p.name,'UNKNOWN'),r.revision,d.source_path,f.locator,snippet(document_fts,4,'[',']',' … ',24),r.sha256,d.source_type,d.library_id FROM document_fts f JOIN document_revisions r ON r.id=f.revision_id JOIN documents d ON d.id=r.document_id AND d.source_path=f.path LEFT JOIN producers p ON p.id=coalesce(r.producer_id,d.producer_id) WHERE document_fts MATCH ?1 AND d.source_type=?3 ORDER BY bm25(document_fts) LIMIT ?2",
            &[terms, &limit, source_type],
        )?;
        Ok(rows
            .iter()
            .map(|row| {
                let id = row.text(1).unwrap_or_default().to_owned();
                let locator = row.text(6).unwrap_or_default().to_owned();
                let label = row.text(0).unwrap_or_default().to_owned();
                SearchHit {
                    library_id: row.text(10).unwrap_or_default().to_owned(),
                    source_type: row.text(9).unwrap_or("UNKNOWN").to_owned(),
                    stable_label: stable_label(&id, &locator, &label),
                    stored_label: label,
                    document_id: id,
                    title: row.text(2).unwrap_or_default().to_owned(),
                    producer: row.text(3).unwrap_or("UNKNOWN").to_owned(),
                    revision: row.text(4).map(str::to_owned),
                    path: row.text(5).unwrap_or_default().to_owned(),
                    locator,
                    snippet: row.text(7).unwrap_or_default().to_owned(),
                    sha256: row.text(8).map(str::to_owned),
                }
            })
            .collect())
    }

    fn search_source_type_cancellable(
        &mut self,
        terms: &str,
        limit: u64,
        source_type: &str,
        cancellation: &CancellationToken,
    ) -> Result<Vec<SearchHit>> {
        let limit = limit.clamp(1, 1000).to_string();
        let rows = self.database.query_cancellable(
            "SELECT f.label,d.id,r.title,coalesce(p.name,'UNKNOWN'),r.revision,d.source_path,f.locator,snippet(document_fts,4,'[',']',' â€¦ ',24),r.sha256,d.source_type,d.library_id FROM document_fts f JOIN document_revisions r ON r.id=f.revision_id JOIN documents d ON d.id=r.document_id AND d.source_path=f.path LEFT JOIN producers p ON p.id=coalesce(r.producer_id,d.producer_id) WHERE document_fts MATCH ?1 AND d.source_type=?3 ORDER BY bm25(document_fts) LIMIT ?2",
            &[terms, &limit, source_type],
            cancellation,
        )?;
        Ok(rows
            .iter()
            .map(|row| {
                let id = row.text(1).unwrap_or_default().to_owned();
                let locator = row.text(6).unwrap_or_default().to_owned();
                let label = row.text(0).unwrap_or_default().to_owned();
                SearchHit {
                    library_id: row.text(10).unwrap_or_default().to_owned(),
                    source_type: row.text(9).unwrap_or("UNKNOWN").to_owned(),
                    stable_label: stable_label(&id, &locator, &label),
                    stored_label: label,
                    document_id: id,
                    title: row.text(2).unwrap_or_default().to_owned(),
                    producer: row.text(3).unwrap_or("UNKNOWN").to_owned(),
                    revision: row.text(4).map(str::to_owned),
                    path: row.text(5).unwrap_or_default().to_owned(),
                    locator,
                    snippet: row.text(7).unwrap_or_default().to_owned(),
                    sha256: row.text(8).map(str::to_owned),
                }
            })
            .collect())
    }

    pub fn show_label(&self, label: &str) -> Result<Option<studio_core::DocumentView>> {
        let rows = self.database.query(
            "SELECT d.id,d.source_path,d.name,d.format,r.size_bytes,r.sha256,d.source_type,r.title,coalesce(p.name,'UNKNOWN'),r.publication_id,r.revision,r.published,arch.name,dev.family,d.document_type,r.license,r.restrictions,r.status,r.metadata_json,la.alias,c.locator,c.text,r.id FROM label_aliases la JOIN labels l ON l.id=la.label_id JOIN document_chunks c ON c.id=l.chunk_id JOIN documents d ON d.id=c.document_id JOIN document_revisions r ON r.id=c.revision_id LEFT JOIN producers p ON p.id=coalesce(r.producer_id,d.producer_id) LEFT JOIN architectures arch ON arch.id=d.architecture_id LEFT JOIN devices dev ON dev.id=d.device_id WHERE la.alias=?1 OR l.label=?1 LIMIT 1",
            &[label],
        )?;
        let Some(row) = rows.first() else {
            return Ok(None);
        };
        let id = row.text(0).unwrap_or_default().to_owned();
        let locator = row.text(20).unwrap_or_default().to_owned();
        let metadata = studio_core::DocumentMetadata {
            id: id.clone(),
            path: row.text(1).unwrap_or_default().to_owned(),
            name: row.text(2).unwrap_or_default().to_owned(),
            format: row.text(3).map(str::to_owned),
            size_bytes: row.number(4),
            sha256: row.text(5).map(str::to_owned),
            source_type: row.text(6).map(str::to_owned),
            title: row.text(7).unwrap_or_default().to_owned(),
            producer: row.text(8).unwrap_or("UNKNOWN").to_owned(),
            publication_id: row.text(9).map(str::to_owned),
            revision: row.text(10).map(str::to_owned),
            published: row.text(11).map(str::to_owned),
            architecture: row.text(12).map(str::to_owned),
            family: row.text(13).map(str::to_owned),
            doc_type: row.text(14).map(str::to_owned),
            license: row.text(15).map(str::to_owned),
            restrictions: row.text(16).map(str::to_owned),
            status: row.text(17).map(str::to_owned),
            metadata_json: row.text(18).map(str::to_owned),
        };
        let revision_id = row.text(22).unwrap_or_default().to_owned();
        let pages = self.database.query(
            "SELECT page_physical,page_printed,section,locator FROM document_pages WHERE revision_id=?1 AND locator=?2 ORDER BY page_physical",
            &[&revision_id, &locator],
        )?.iter().map(|page| studio_core::PageReference {
            physical_page: page.number(0),
            printed_page: page.text(1).map(str::to_owned),
            section: page.text(2).map(str::to_owned),
            locator: page.text(3).unwrap_or_default().to_owned(),
        }).collect();
        Ok(Some(studio_core::DocumentView {
            metadata,
            stored_label: row.text(19).unwrap_or_default().to_owned(),
            locator,
            excerpt: row.text(21).unwrap_or_default().to_owned(),
            pages,
        }))
    }

    pub fn has_revision(&self, document_id: &str, sha256: &str) -> Result<bool> {
        let rows = self.database.query(
            "SELECT 1 FROM document_revisions WHERE document_id=?1 AND lower(sha256)=lower(?2) LIMIT 1",
            &[document_id, sha256],
        )?;
        Ok(!rows.is_empty())
    }

    fn transaction<T>(&self, action: impl FnOnce(&Database) -> Result<T>) -> Result<T> {
        run(&self.database, "BEGIN IMMEDIATE")?;
        match action(&self.database) {
            Ok(value) => match run(&self.database, "COMMIT") {
                Ok(()) => Ok(value),
                Err(error) => {
                    let _ = run(&self.database, "ROLLBACK");
                    Err(error)
                }
            },
            Err(error) => {
                let _ = run(&self.database, "ROLLBACK");
                Err(error)
            }
        }
    }

    /// Insert a new revision without changing older revision identities. An identical
    /// SHA256 returns the existing revision ID and does not replace its index rows.
    pub fn index_document(&self, input: &IndexDocument) -> Result<(String, bool)> {
        if input.sha256.len() != 64 || !input.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(StudioError(
                "SHA256 deve contenere 64 cifre esadecimali".into(),
            ));
        }
        let sha256 = input.sha256.to_ascii_lowercase();
        self.transaction(|database| {
        let existing = database.query(
            "SELECT r.id,d.source_path FROM document_revisions r JOIN documents d ON d.id=r.document_id WHERE r.document_id=?1 AND lower(r.sha256)=lower(?2) LIMIT 1",
            &[&input.id, &sha256],
        )?;
        if let Some(row) = existing.first() {
            let revision_id = row.text(0).unwrap_or_default().to_owned();
            let previous_path = row.text(1).unwrap_or_default();
            if previous_path != input.path {
                let path_owners = database.query(
                    "SELECT count(*) FROM documents WHERE source_path=?1",
                    &[previous_path],
                )?;
                if path_owners.first().and_then(|value| value.number(0)).unwrap_or(0) > 1 {
                    return Err(StudioError(
                        "Percorso precedente condiviso da più documenti; aggiornamento del path ambiguo".into(),
                    ));
                }
                database.query(
                    "UPDATE documents SET source_path=?2,name=?3,format=?4 WHERE id=?1",
                    &[&input.id, &input.path, &input.name, &input.format],
                )?;
                database.query(
                    "UPDATE document_fts SET path=?2 WHERE revision_id IN (SELECT id FROM document_revisions WHERE document_id=?1)",
                    &[&input.id, &input.path],
                )?;
                database.query(
                    "UPDATE document_metadata_fts SET path=?2 WHERE path=?1",
                    &[previous_path, &input.path],
                )?;
            }
            return Ok((revision_id, true));
        }
        let revision_id = format!("{}:{}", input.id, &sha256[..12]);
        database.query("INSERT OR IGNORE INTO libraries(id,name,root_uri) VALUES(?1,?1,NULL)", &[&input.library_id])?;
        if let Some(producer) = &input.producer {
            database.query("INSERT OR IGNORE INTO producers(id,name) VALUES(?1,?1)", &[producer])?;
        }
        database.query("INSERT OR IGNORE INTO document_blobs(sha256,size_bytes) VALUES(?1,?2)", &[&sha256, &input.size_bytes.to_string()])?;
        let library = input.library_id.as_str();
        let current = database.query(
            "SELECT id FROM documents WHERE id=?1",
            &[&input.id],
        )?;
        if current.is_empty() {
            let producer = input.producer.as_deref().unwrap_or("");
            database.query(
                "INSERT INTO documents(id,library_id,source_path,name,format,producer_id,source_type,document_type,producer_raw) VALUES(?1,?2,?3,?4,?5,NULLIF(?6,''),?7,?8,?6)",
                &[&input.id, library, &input.path, &input.name, &input.format, producer, &input.source_type, &input.document_type],
            )?;
        }
        database.query(
            "INSERT INTO document_revisions(id,document_id,revision,published,sha256,size_bytes,title,metadata_json,producer_id) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,NULLIF(?9,''))",
            &[&revision_id, &input.id, input.revision.as_deref().unwrap_or(""), input.published.as_deref().unwrap_or(""), &sha256, &input.size_bytes.to_string(), &input.title, input.metadata_json.as_deref().unwrap_or(""), input.producer.as_deref().unwrap_or("")],
        )?;
        database.query(
            "UPDATE documents SET current_revision_id=?2,source_path=?3,name=?4,format=?5,producer_id=NULLIF(?6,''),source_type=?7,document_type=?8 WHERE id=?1",
            &[&input.id, &revision_id, &input.path, &input.name, &input.format, input.producer.as_deref().unwrap_or(""), &input.source_type, &input.document_type],
        )?;
        database.query(
            "INSERT INTO document_metadata_fts(title,producer,revision,path) VALUES(?1,?2,?3,?4)",
            &[&input.title, input.producer.as_deref().unwrap_or(""), input.revision.as_deref().unwrap_or(""), &input.path],
        )?;
        for (index, page) in input.pages.iter().enumerate() {
            database.query(
                "INSERT INTO document_pages(revision_id,ordinal,page_physical,page_printed,section,locator,text) VALUES(?1,?2,?3,?4,?5,?6,?7)",
                &[&revision_id, &(index as u64 + 1).to_string(), &page.physical_page.map(|n| n.to_string()).unwrap_or_default(), page.printed_page.as_deref().unwrap_or(""), page.section.as_deref().unwrap_or(""), page.locator.as_deref().unwrap_or(""), &page.text],
            )?;
            if let Some(section) = page.section.as_deref().filter(|value| !value.is_empty()) {
                let section_id = format!("{}:{}:{}", revision_id, page.locator.as_deref().unwrap_or(""), section);
                let page_number = page.physical_page.map(|value| value.to_string()).unwrap_or_default();
                database.query(
                    "INSERT INTO document_sections(id,revision_id,title,locator,first_page,last_page,source) VALUES(?1,?2,?3,?4,NULLIF(?5,''),NULLIF(?5,''),'native_index') ON CONFLICT(id) DO UPDATE SET first_page=min(coalesce(first_page,excluded.first_page),coalesce(excluded.first_page,first_page)),last_page=max(coalesce(last_page,excluded.last_page),coalesce(excluded.last_page,last_page))",
                    &[&section_id, &revision_id, section, page.locator.as_deref().unwrap_or(""), &page_number],
                )?;
            }
        }
        for (ordinal, chunk) in input.chunks.iter().enumerate() {
            database.query(
                "INSERT INTO document_chunks(id,document_id,revision_id,ordinal,label,locator,text,source_hash,provenance) VALUES(?1,?2,?3,?4,?5,?6,?7,?8,'native_index')",
                &[&chunk.id, &input.id, &revision_id, &(ordinal as u64 + 1).to_string(), &chunk.label, &chunk.locator, &chunk.text, &sha256],
            )?;
            database.query(
                "INSERT INTO labels(id,revision_id,chunk_id,label,kind,origin) VALUES(?1,?2,?1,?3,'chunk','studio')",
                &[&chunk.id, &revision_id, &chunk.label],
            )?;
            database.query(
                "INSERT INTO label_aliases(alias,label_id,kind) VALUES(?1,?2,'label')",
                &[&chunk.label, &chunk.id],
            )?;
            database.query(
                "INSERT INTO document_fts(label,path,locator,revision_id,text) VALUES(?1,?2,?3,?4,?5)",
                &[&chunk.label, &input.path, &chunk.locator, &revision_id, &chunk.text],
            )?;
        }
        Ok((revision_id, false))
        })
    }

    pub fn backup_to(&self, destination: impl AsRef<Path>) -> Result<()> {
        backup_to(self.database.path(), destination).map(|_| ())
    }

    pub fn restore_to(backup: impl AsRef<Path>, destination: impl AsRef<Path>) -> Result<()> {
        let source = Database::open_read_only(backup.as_ref())?;
        Self::validate_schema(&source)?;
        if source.integrity_check()? != "ok" {
            return Err(StudioError(
                "Il backup Studio non supera integrity_check".into(),
            ));
        }
        backup_to(backup, destination).map(|_| ())
    }

    fn validate_schema(database: &Database) -> Result<()> {
        let version = database
            .query("PRAGMA user_version", &[])?
            .first()
            .and_then(|row| row.number(0))
            .unwrap_or(0);
        if version != STUDIO_SCHEMA_VERSION {
            return Err(StudioError(format!(
                "Versione schema Studio non supportata: {version}"
            )));
        }
        if database.integrity_check()? != "ok" {
            return Err(StudioError(
                "Il database Studio non supera integrity_check".into(),
            ));
        }
        Ok(())
    }
}

fn scalar_count(database: &Database, sql: &str) -> Result<u64> {
    Ok(database
        .query(sql, &[])?
        .first()
        .and_then(|row| row.number(0))
        .unwrap_or(0))
}

fn document_metadata_from_row(row: &crate::QueryRow) -> DocumentMetadata {
    DocumentMetadata {
        id: row.text(0).unwrap_or_default().to_owned(),
        path: row.text(1).unwrap_or_default().to_owned(),
        name: row.text(2).unwrap_or_default().to_owned(),
        format: row.text(3).map(str::to_owned),
        size_bytes: row.number(4),
        sha256: row.text(5).map(str::to_owned),
        source_type: row.text(6).map(str::to_owned),
        title: row.text(7).unwrap_or_default().to_owned(),
        producer: row.text(8).unwrap_or("UNKNOWN").to_owned(),
        publication_id: row.text(9).map(str::to_owned),
        revision: row.text(10).map(str::to_owned),
        published: row.text(11).map(str::to_owned),
        architecture: row.text(12).map(str::to_owned),
        family: row.text(13).map(str::to_owned),
        doc_type: row.text(14).map(str::to_owned),
        license: row.text(15).map(str::to_owned),
        restrictions: row.text(16).map(str::to_owned),
        status: row.text(17).map(str::to_owned),
        metadata_json: row.text(18).map(str::to_owned),
    }
}

fn run(database: &Database, sql: &str) -> Result<()> {
    database.query(sql, &[]).map(|_| ())
}

fn check_cancelled(token: &CancellationToken) -> Result<()> {
    if token.is_cancelled() {
        Err(StudioError(
            "Operazione annullata; transazione ripristinata".into(),
        ))
    } else {
        Ok(())
    }
}

fn counts(database: &Database) -> Result<MigrationCounts> {
    let count = |sql: &str| -> Result<u64> {
        Ok(database
            .query(sql, &[])?
            .first()
            .and_then(|row| row.number(0))
            .unwrap_or(0))
    };
    Ok(MigrationCounts {
        documents: count("SELECT count(*) FROM documents")?,
        revisions: count("SELECT count(*) FROM document_revisions")?,
        pages: count("SELECT count(*) FROM document_pages")?,
        chunks: count("SELECT count(*) FROM document_chunks")?,
        labels: count("SELECT count(*) FROM labels")?,
        indexed_chunks: count("SELECT count(*) FROM document_fts")?,
        symbols: count("SELECT count(*) FROM symbols")?,
        blob_hashes: count("SELECT count(*) FROM document_blobs")?,
    })
}

fn read_only_uri(path: &Path) -> Result<String> {
    let canonical = path.canonicalize()?;
    let path = canonical.to_string_lossy().replace('\\', "/");
    let mut encoded = String::new();
    for byte in path.bytes() {
        match byte {
            b'%' => encoded.push_str("%25"),
            b'?' => encoded.push_str("%3F"),
            b'#' => encoded.push_str("%23"),
            byte if byte.is_ascii_alphanumeric() || b"/:._-".contains(&byte) => {
                encoded.push(byte as char)
            }
            byte => encoded.push_str(&format!("%{byte:02X}")),
        }
    }
    if encoded.len() < 3 || !encoded.as_bytes().get(1).is_some_and(|byte| *byte == b':') {
        return Ok(format!("file://{encoded}?mode=ro"));
    }
    Ok(format!("file:///{encoded}?mode=ro"))
}

const SCHEMA_V1: &[&str] = &[
    "CREATE TABLE schema_migrations(version INTEGER PRIMARY KEY,applied_at TEXT NOT NULL,description TEXT NOT NULL)",
    "CREATE TABLE legacy_meta(key TEXT PRIMARY KEY,value TEXT NOT NULL)",
    "CREATE TABLE libraries(id TEXT PRIMARY KEY,name TEXT NOT NULL,root_uri TEXT,created_at TEXT NOT NULL DEFAULT (datetime('now')))",
    "CREATE TABLE producers(id TEXT PRIMARY KEY,name TEXT NOT NULL UNIQUE,official_url TEXT)",
    "CREATE TABLE devices(id TEXT PRIMARY KEY,name TEXT NOT NULL,producer_id TEXT REFERENCES producers(id),family TEXT,kind TEXT)",
    "CREATE TABLE architectures(id TEXT PRIMARY KEY,name TEXT NOT NULL UNIQUE)",
    "CREATE TABLE documents(id TEXT PRIMARY KEY,library_id TEXT NOT NULL REFERENCES libraries(id),source_path TEXT NOT NULL,name TEXT NOT NULL,format TEXT,producer_id TEXT REFERENCES producers(id),device_id TEXT REFERENCES devices(id),architecture_id TEXT REFERENCES architectures(id),source_type TEXT,document_type TEXT,producer_raw TEXT,architecture_raw TEXT,family_raw TEXT,license_id TEXT REFERENCES licenses(id),current_revision_id TEXT REFERENCES document_revisions(id),UNIQUE(library_id,source_path))",
    "CREATE TABLE document_blobs(sha256 TEXT PRIMARY KEY,size_bytes INTEGER NOT NULL)",
    "CREATE TABLE document_revisions(id TEXT PRIMARY KEY,document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,revision TEXT,published TEXT,publication_id TEXT,sha256 TEXT REFERENCES document_blobs(sha256),size_bytes INTEGER,title TEXT,metadata_json TEXT,status TEXT,restrictions TEXT,producer_id TEXT REFERENCES producers(id),license TEXT,mtime_ns INTEGER,analysis_version INTEGER,updated_at TEXT,UNIQUE(document_id,sha256))",
    "CREATE TABLE document_pages(id INTEGER PRIMARY KEY,revision_id TEXT NOT NULL REFERENCES document_revisions(id) ON DELETE CASCADE,ordinal INTEGER,page_physical INTEGER,page_printed TEXT,section TEXT,locator TEXT,text TEXT,source_hash TEXT)",
    "CREATE TABLE document_sections(id TEXT PRIMARY KEY,revision_id TEXT NOT NULL REFERENCES document_revisions(id) ON DELETE CASCADE,title TEXT NOT NULL,locator TEXT,first_page INTEGER,last_page INTEGER,source TEXT NOT NULL)",
    "CREATE TABLE document_chunks(id TEXT PRIMARY KEY,document_id TEXT NOT NULL REFERENCES documents(id) ON DELETE CASCADE,revision_id TEXT NOT NULL REFERENCES document_revisions(id) ON DELETE CASCADE,ordinal INTEGER,label TEXT NOT NULL,locator TEXT,text TEXT,source_hash TEXT,generated_description TEXT,provenance TEXT)",
    "CREATE TABLE document_references(id TEXT PRIMARY KEY,revision_id TEXT REFERENCES document_revisions(id),target_document_id TEXT REFERENCES documents(id),legacy_from_document TEXT,legacy_to_document TEXT,target TEXT,locator TEXT,kind TEXT NOT NULL,metadata_json TEXT)",
    "CREATE TABLE labels(id TEXT PRIMARY KEY,revision_id TEXT REFERENCES document_revisions(id),chunk_id TEXT REFERENCES document_chunks(id),label TEXT NOT NULL,kind TEXT NOT NULL,origin TEXT NOT NULL,UNIQUE(label,origin))",
    "CREATE TABLE label_aliases(alias TEXT PRIMARY KEY,label_id TEXT REFERENCES labels(id),kind TEXT NOT NULL)",
    "CREATE TABLE licenses(id TEXT PRIMARY KEY,name TEXT NOT NULL,terms TEXT,source TEXT)",
    "CREATE TABLE revision_licenses(revision_id TEXT NOT NULL REFERENCES document_revisions(id) ON DELETE CASCADE,license_id TEXT NOT NULL REFERENCES licenses(id),PRIMARY KEY(revision_id,license_id))",
    "CREATE TABLE official_sources(id TEXT PRIMARY KEY,producer_id TEXT REFERENCES producers(id),legacy_producer TEXT,url TEXT NOT NULL UNIQUE,kind TEXT,feed_url TEXT,checked_at TEXT,etag TEXT,last_modified TEXT,status TEXT)",
    "CREATE TABLE projects(id TEXT PRIMARY KEY,name TEXT NOT NULL,root_path TEXT NOT NULL UNIQUE,github_repo TEXT,active INTEGER NOT NULL DEFAULT 0,created_at TEXT,updated_at TEXT)",
    "CREATE TABLE repositories(id TEXT PRIMARY KEY,project_id TEXT REFERENCES projects(id),revision_id TEXT REFERENCES document_revisions(id),legacy_document_id TEXT,remote TEXT,commit_id TEXT,branch TEXT,legacy_id TEXT)",
    "CREATE TABLE source_files(id TEXT PRIMARY KEY,project_id TEXT REFERENCES projects(id),legacy_project_id TEXT,relative_path TEXT NOT NULL,format TEXT,size_bytes INTEGER,working_sha256 TEXT,commit_sha TEXT,git_state TEXT,staged_state TEXT,mtime_ns INTEGER,index_version INTEGER,crate TEXT,updated_at TEXT)",
    "CREATE TABLE symbols(id TEXT PRIMARY KEY,project_id TEXT REFERENCES projects(id),source_file_id TEXT REFERENCES source_files(id),legacy_project_id TEXT,legacy_file_id TEXT,name TEXT,kind TEXT,line_start INTEGER,line_end INTEGER,verification TEXT,reference TEXT)",
    "CREATE TABLE documentation_code_relations(id TEXT PRIMARY KEY,source_kind TEXT,source_ref TEXT,target_kind TEXT,target_ref TEXT,relation TEXT,verification TEXT,created_by TEXT,created_at TEXT,note TEXT)",
    "CREATE TABLE bookmarks(id TEXT PRIMARY KEY,revision_id TEXT NOT NULL REFERENCES document_revisions(id),label TEXT,locator TEXT,page_physical INTEGER,created_at TEXT NOT NULL DEFAULT (datetime('now')))",
    "CREATE TABLE annotations(id TEXT PRIMARY KEY,revision_id TEXT NOT NULL REFERENCES document_revisions(id),label TEXT,locator TEXT,body TEXT NOT NULL,created_at TEXT NOT NULL DEFAULT (datetime('now')),updated_at TEXT)",
    "CREATE TABLE acquisitions(id TEXT PRIMARY KEY,revision_id TEXT REFERENCES document_revisions(id),legacy_document_id TEXT,old_revision TEXT,new_revision TEXT,detected_at TEXT,source_url TEXT,details TEXT)",
    "CREATE TABLE capabilities(id TEXT PRIMARY KEY,revision_id TEXT REFERENCES document_revisions(id),name TEXT,architecture_id TEXT REFERENCES architectures(id),legacy_architecture TEXT,evidence TEXT,locator TEXT)",
    "CREATE TABLE missing_documents(id TEXT PRIMARY KEY,title TEXT,producer TEXT,publication_id TEXT,revision TEXT,priority TEXT,reason TEXT,official_url TEXT,status TEXT)",
    "CREATE TABLE repository_snapshots(id TEXT PRIMARY KEY,project_id TEXT REFERENCES projects(id),legacy_project_id TEXT,observed_at TEXT,branch TEXT,head_sha TEXT,upstream TEXT,ahead INTEGER,behind INTEGER,status_json TEXT)",
    "CREATE TABLE github_cache(repo TEXT PRIMARY KEY,observed_at TEXT,cache_state TEXT,etag TEXT,rate_remaining INTEGER,payload_json TEXT,error TEXT)",
    "CREATE VIRTUAL TABLE document_fts USING fts5(label UNINDEXED,path UNINDEXED,locator UNINDEXED,revision_id UNINDEXED,text,tokenize='unicode61 remove_diacritics 2')",
    "CREATE VIRTUAL TABLE document_metadata_fts USING fts5(title,producer,revision,path,tokenize='unicode61 remove_diacritics 2')",
    "CREATE VIRTUAL TABLE project_fts USING fts5(label UNINDEXED,project_id UNINDEXED,repository UNINDEXED,commit_sha UNINDEXED,path UNINDEXED,line_start UNINDEXED,line_end UNINDEXED,git_state UNINDEXED,text,tokenize='unicode61 remove_diacritics 2')",
    "CREATE TABLE legacy_migration(source_table TEXT NOT NULL,source_key TEXT NOT NULL,target_table TEXT NOT NULL,target_key TEXT NOT NULL,PRIMARY KEY(source_table,source_key))",
    "CREATE INDEX idx_revisions_sha256 ON document_revisions(sha256)",
    "CREATE INDEX idx_pages_revision_locator ON document_pages(revision_id,locator)",
    "CREATE INDEX idx_chunks_revision_locator ON document_chunks(revision_id,locator)",
    "CREATE INDEX idx_symbols_project_name ON symbols(project_id,name)",
];

const MIGRATE_LEGACY_V1: &[&str] = &[
    "INSERT INTO libraries(id,name,root_uri) VALUES('legacy-library','Imported legacy library',NULL)",
    "INSERT INTO producers(id,name) SELECT DISTINCT producer,producer FROM legacy.documents WHERE producer IS NOT NULL AND producer<>'' AND producer<>'UNKNOWN'",
    "INSERT INTO architectures(id,name) SELECT DISTINCT architecture,architecture FROM legacy.documents WHERE architecture IS NOT NULL AND architecture<>'' AND architecture<>'UNKNOWN'",
    "INSERT INTO devices(id,name,family,kind) SELECT DISTINCT family,family,family,'legacy_family' FROM legacy.documents WHERE family IS NOT NULL AND family<>'' AND family<>'UNKNOWN'",
    "INSERT INTO documents(id,library_id,source_path,name,format,producer_id,device_id,architecture_id,source_type,document_type,producer_raw,architecture_raw,family_raw) SELECT id,'legacy-library',path,name,format,NULLIF(producer,'UNKNOWN'),NULLIF(family,'UNKNOWN'),NULLIF(architecture,'UNKNOWN'),source_type,doc_type,producer,architecture,family FROM legacy.documents",
    "INSERT OR IGNORE INTO document_blobs(sha256,size_bytes) SELECT sha256,max(coalesce(size_bytes,0)) FROM legacy.documents WHERE sha256 IS NOT NULL GROUP BY sha256",
    "INSERT INTO document_revisions(id,document_id,revision,published,publication_id,sha256,size_bytes,title,metadata_json,status,restrictions,producer_id,license,mtime_ns,analysis_version,updated_at) SELECT id,id,revision,published,publication_id,sha256,size_bytes,title,metadata_json,status,restrictions,NULLIF(producer,'UNKNOWN'),license,mtime_ns,analysis_version,updated_at FROM legacy.documents",
    "UPDATE documents SET current_revision_id=id",
    "INSERT INTO document_pages(id,revision_id,ordinal,page_physical,page_printed,section,locator,text,source_hash) SELECT id,document_id,id,page_physical,page_printed,section,locator,text,source_hash FROM legacy.pages",
    "INSERT INTO document_sections(id,revision_id,title,locator,first_page,last_page,source) SELECT document_id||':'||coalesce(locator,'')||':'||section,document_id,section,locator,min(page_physical),max(page_physical),'legacy_pages' FROM legacy.pages WHERE section IS NOT NULL AND section<>'' GROUP BY document_id,section,locator",
    "INSERT INTO document_chunks(id,document_id,revision_id,ordinal,label,locator,text,source_hash,generated_description,provenance) SELECT id,document_id,document_id,row_number() OVER (PARTITION BY document_id ORDER BY id),label,locator,text,source_hash,generated_description,provenance FROM legacy.chunks",
    "INSERT INTO labels(id,revision_id,chunk_id,label,kind,origin) SELECT id,document_id,id,label,'legacy_chunk','legacy' FROM legacy.chunks",
    "INSERT OR IGNORE INTO labels(id,revision_id,chunk_id,label,kind,origin) SELECT 'legacy-label:'||id,document_id,chunk_id,label,kind,origin FROM legacy.labels",
    "INSERT INTO label_aliases(alias,label_id,kind) SELECT label,id,'canonical' FROM labels",
    "INSERT OR IGNORE INTO label_aliases(alias,label_id,kind) SELECT f.label,l.id,'legacy_fts' FROM legacy.content_fts f JOIN documents d ON d.source_path=f.path JOIN document_chunks c ON c.document_id=d.id AND c.locator=f.locator JOIN labels l ON l.chunk_id=c.id",
    "INSERT INTO document_fts(label,path,locator,revision_id,text) SELECT f.label,f.path,f.locator,d.current_revision_id,f.text FROM legacy.content_fts f JOIN documents d ON d.source_path=f.path",
    "INSERT INTO document_metadata_fts(title,producer,revision,path) SELECT title,producer,revision,path FROM legacy.documents_fts",
    "INSERT INTO project_fts(label,project_id,repository,commit_sha,path,line_start,line_end,git_state,text) SELECT label,project_id,repository,commit_sha,path,line_start,line_end,git_state,text FROM legacy.project_fts",
    "INSERT INTO official_sources(id,producer_id,legacy_producer,url,kind,feed_url,checked_at,etag,last_modified,status) SELECT CAST(s.id AS TEXT),(SELECT p.id FROM producers p WHERE p.name=s.producer LIMIT 1),s.producer,s.url,s.kind,s.feed_url,s.checked_at,s.etag,s.last_modified,s.status FROM legacy.official_sources s",
    "INSERT INTO licenses(id,name,terms,source) SELECT DISTINCT license,license,NULL,'legacy_documents' FROM legacy.documents WHERE license IS NOT NULL AND license<>''",
    "INSERT INTO revision_licenses(revision_id,license_id) SELECT id,license FROM legacy.documents WHERE license IS NOT NULL AND license<>''",
    "UPDATE documents SET license_id=(SELECT r.license FROM document_revisions r WHERE r.document_id=documents.id LIMIT 1)",
    "INSERT INTO projects(id,name,root_path,github_repo,active,created_at,updated_at) SELECT id,name,root_path,github_repo,active,created_at,updated_at FROM legacy.projects",
    "INSERT INTO repositories(id,project_id,revision_id,legacy_document_id,remote,commit_id,branch,legacy_id) SELECT 'legacy-repository:'||id,NULL,CASE WHEN EXISTS(SELECT 1 FROM document_revisions r WHERE r.id=legacy.repositories.document_id) THEN document_id ELSE NULL END,document_id,remote,commit_id,branch,CAST(id AS TEXT) FROM legacy.repositories",
    "INSERT INTO source_files(id,project_id,legacy_project_id,relative_path,format,size_bytes,working_sha256,commit_sha,git_state,staged_state,mtime_ns,index_version,crate,updated_at) SELECT id,NULL,project_id,relative_path,format,size_bytes,working_sha256,commit_sha,git_state,staged_state,mtime_ns,index_version,crate,updated_at FROM legacy.workspace_files",
    "INSERT INTO symbols(id,project_id,source_file_id,legacy_project_id,legacy_file_id,name,kind,line_start,line_end,verification,reference) SELECT id,NULL,NULL,project_id,file_id,name,kind,line_start,line_end,verification,reference FROM legacy.symbols",
    "INSERT INTO documentation_code_relations(id,source_kind,source_ref,target_kind,target_ref,relation,verification,created_by,created_at,note) SELECT id,source_kind,source_ref,target_kind,target_ref,relation,verification,created_by,created_at,note FROM legacy.knowledge_links",
    "INSERT INTO document_references(id,revision_id,target_document_id,legacy_from_document,legacy_to_document,target,locator,kind,metadata_json) SELECT 'legacy-crossref:'||x.id,CASE WHEN EXISTS(SELECT 1 FROM document_revisions r WHERE r.id=x.from_document) THEN x.from_document ELSE NULL END,CASE WHEN EXISTS(SELECT 1 FROM documents d WHERE d.id=x.to_document) THEN x.to_document ELSE NULL END,x.from_document,x.to_document,x.target,x.locator,'cross_reference',NULL FROM legacy.crossrefs x",
    "INSERT INTO acquisitions(id,revision_id,legacy_document_id,old_revision,new_revision,detected_at,source_url,details) SELECT 'legacy-update:'||u.id,CASE WHEN EXISTS(SELECT 1 FROM document_revisions r WHERE r.id=u.document_id) THEN u.document_id ELSE NULL END,u.document_id,old_revision,new_revision,detected_at,source_url,details FROM legacy.update_history u",
    "INSERT INTO capabilities(id,revision_id,name,architecture_id,legacy_architecture,evidence,locator) SELECT 'legacy-capability:'||c.id,CASE WHEN EXISTS(SELECT 1 FROM document_revisions r WHERE r.id=c.document_id) THEN c.document_id ELSE NULL END,c.name,(SELECT a.id FROM architectures a WHERE a.name=c.architecture LIMIT 1),c.architecture,c.evidence,c.locator FROM legacy.capabilities c",
    "INSERT INTO missing_documents(id,title,producer,publication_id,revision,priority,reason,official_url,status) SELECT 'legacy-missing:'||id,title,producer,publication_id,revision,priority,reason,official_url,status FROM legacy.missing_documents",
    "INSERT INTO repository_snapshots(id,project_id,legacy_project_id,observed_at,branch,head_sha,upstream,ahead,behind,status_json) SELECT 'legacy-snapshot:'||id,NULL,project_id,observed_at,branch,head_sha,upstream,ahead,behind,status_json FROM legacy.repo_snapshots",
    "INSERT INTO github_cache(repo,observed_at,cache_state,etag,rate_remaining,payload_json,error) SELECT repo,observed_at,cache_state,etag,rate_remaining,payload_json,error FROM legacy.github_cache",
    "INSERT INTO legacy_meta(key,value) SELECT key,value FROM legacy.meta",
    "INSERT INTO legacy_migration(source_table,source_key,target_table,target_key) SELECT 'documents',id,'documents',id FROM legacy.documents",
    "INSERT INTO legacy_migration(source_table,source_key,target_table,target_key) SELECT 'pages',CAST(id AS TEXT),'document_pages',CAST(id AS TEXT) FROM legacy.pages",
    "INSERT INTO legacy_migration(source_table,source_key,target_table,target_key) SELECT 'chunks',id,'document_chunks',id FROM legacy.chunks",
    "INSERT INTO legacy_migration(source_table,source_key,target_table,target_key) SELECT 'symbols',id,'symbols',id FROM legacy.symbols",
];

#[cfg(test)]
mod tests {
    use super::{IndexChunk, IndexDocument, IndexPage, StudioStore};
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };
    use studio_core::CancellationToken;

    fn temp_path(suffix: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "studio-a1-{suffix}-{}-{stamp}.sqlite3",
            std::process::id()
        ))
    }

    const LEGACY_FIXTURE_SCHEMA: &[&str] = &[
        "CREATE TABLE meta(key TEXT,value TEXT)",
        "CREATE TABLE documents(id TEXT,path TEXT,name TEXT,format TEXT,producer TEXT,family TEXT,architecture TEXT,source_type TEXT,doc_type TEXT,sha256 TEXT,size_bytes INTEGER,revision TEXT,published TEXT,publication_id TEXT,title TEXT,metadata_json TEXT,status TEXT,restrictions TEXT,license TEXT,mtime_ns INTEGER,analysis_version INTEGER,updated_at TEXT)",
        "CREATE TABLE pages(id INTEGER,document_id TEXT,page_physical INTEGER,page_printed TEXT,section TEXT,locator TEXT,text TEXT,source_hash TEXT)",
        "CREATE TABLE chunks(id TEXT,document_id TEXT,label TEXT,locator TEXT,text TEXT,source_hash TEXT,generated_description TEXT,provenance TEXT)",
        "CREATE TABLE labels(id TEXT,document_id TEXT,chunk_id TEXT,label TEXT,kind TEXT,origin TEXT)",
        "CREATE VIRTUAL TABLE content_fts USING fts5(label UNINDEXED,path UNINDEXED,locator UNINDEXED,text)",
        "CREATE VIRTUAL TABLE documents_fts USING fts5(title,producer,revision,path)",
        "CREATE VIRTUAL TABLE project_fts USING fts5(label UNINDEXED,project_id UNINDEXED,repository UNINDEXED,commit_sha UNINDEXED,path UNINDEXED,line_start UNINDEXED,line_end UNINDEXED,git_state UNINDEXED,text)",
        "CREATE TABLE official_sources(id INTEGER,producer TEXT,url TEXT,kind TEXT,feed_url TEXT,checked_at TEXT,etag TEXT,last_modified TEXT,status TEXT)",
        "CREATE TABLE projects(id TEXT,name TEXT,root_path TEXT,github_repo TEXT,active INTEGER,created_at TEXT,updated_at TEXT)",
        "CREATE TABLE repositories(id INTEGER,document_id TEXT,remote TEXT,commit_id TEXT,branch TEXT)",
        "CREATE TABLE workspace_files(id TEXT,project_id TEXT,relative_path TEXT,format TEXT,size_bytes INTEGER,working_sha256 TEXT,commit_sha TEXT,git_state TEXT,staged_state TEXT,mtime_ns INTEGER,index_version INTEGER,crate TEXT,updated_at TEXT)",
        "CREATE TABLE symbols(id TEXT,project_id TEXT,file_id TEXT,name TEXT,kind TEXT,line_start INTEGER,line_end INTEGER,verification TEXT,reference TEXT)",
        "CREATE TABLE knowledge_links(id TEXT,source_kind TEXT,source_ref TEXT,target_kind TEXT,target_ref TEXT,relation TEXT,verification TEXT,created_by TEXT,created_at TEXT,note TEXT)",
        "CREATE TABLE crossrefs(id TEXT,from_document TEXT,to_document TEXT,target TEXT,locator TEXT)",
        "CREATE TABLE update_history(id INTEGER,document_id TEXT,old_revision TEXT,new_revision TEXT,detected_at TEXT,source_url TEXT,details TEXT)",
        "CREATE TABLE capabilities(id INTEGER,document_id TEXT,name TEXT,architecture TEXT,evidence TEXT,locator TEXT)",
        "CREATE TABLE missing_documents(id TEXT,title TEXT,producer TEXT,publication_id TEXT,revision TEXT,priority TEXT,reason TEXT,official_url TEXT,status TEXT)",
        "CREATE TABLE repo_snapshots(id TEXT,project_id TEXT,observed_at TEXT,branch TEXT,head_sha TEXT,upstream TEXT,ahead INTEGER,behind INTEGER,status_json TEXT)",
        "CREATE TABLE github_cache(repo TEXT,observed_at TEXT,cache_state TEXT,etag TEXT,rate_remaining INTEGER,payload_json TEXT,error TEXT)",
    ];

    fn legacy_snapshot(suffix: &str) -> PathBuf {
        let path = temp_path(suffix);
        let database = crate::Database::open_create(&path).unwrap();
        for sql in LEGACY_FIXTURE_SCHEMA {
            super::run(&database, sql).unwrap();
        }
        for sql in [
            "INSERT INTO documents VALUES('doc-1','fixture/reference.txt','reference.txt','txt','Example Org','Example Family','generic','SOURCE_DOCUMENT','REFERENCE','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',64,'1','2026-01-01','EXAMPLE-1','Synthetic Reference Fixture','{}','READABLE','UNRESTRICTED',NULL,1,1,'2026-01-01T00:00:00Z')",
            "INSERT INTO pages VALUES(1,'doc-1',1,'1','Test Section','page:1','Synthetic INVLPGB x2APIC Secure Boot xHCI fixture','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa')",
            "INSERT INTO chunks VALUES('chunk-1','doc-1','sw:fixture:doc-1:page:1','page:1','Synthetic INVLPGB x2APIC Secure Boot xHCI fixture','aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa',NULL,'synthetic_test_fixture')",
            "INSERT INTO labels VALUES('label-1','doc-1','chunk-1','sw:fixture:doc-1:page:1','chunk','legacy')",
            "INSERT INTO content_fts VALUES('sw:fixture:doc-1:page:1','fixture/reference.txt','page:1','Synthetic INVLPGB x2APIC Secure Boot xHCI fixture')",
            "INSERT INTO documents_fts VALUES('Synthetic Reference Fixture','Example Org','1','fixture/reference.txt')",
            "INSERT INTO meta VALUES('schema_version','legacy-fixture-1')",
        ] {
            super::run(&database, sql).unwrap();
        }
        drop(database);
        path
    }

    fn cleanup_sqlite(path: &std::path::Path) {
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(format!("{}-wal", path.display()));
        let _ = fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn migrates_synthetic_legacy_fixture_repeatably_and_preserves_search_and_labels() {
        if !cfg!(windows) {
            return;
        }
        let legacy = legacy_snapshot("synthetic-legacy");
        let first = temp_path("migration-one");
        let second = temp_path("migration-two");
        let mut progress = Vec::new();
        let result = StudioStore::migrate_legacy_with_control(
            &legacy,
            &first,
            &CancellationToken::default(),
            |state| progress.push(state),
        )
        .unwrap();
        assert!(
            progress
                .last()
                .is_some_and(|s| s.phase == "validation" && s.completed == s.total)
        );
        assert_eq!(
            (
                result.documents,
                result.revisions,
                result.pages,
                result.chunks,
                result.labels,
                result.indexed_chunks,
                result.blob_hashes
            ),
            (1, 1, 1, 1, 1, 1, 1)
        );
        let store = StudioStore::open_read_only(&first).unwrap();
        assert_eq!(store.integrity_check().unwrap(), "ok");
        assert_eq!(store.foreign_key_violations().unwrap(), 0);
        let matched = store
            .documents_matching_source_evidence(&["EXAMPLE-1".into()], &["a".repeat(64)])
            .unwrap();
        assert_eq!(matched.len(), 1);
        assert_eq!(matched[0].publication_id.as_deref(), Some("EXAMPLE-1"));
        assert!(
            store
                .documents_matching_source_evidence(&["unrelated".into()], &["b".repeat(64)])
                .unwrap()
                .is_empty()
        );
        let hit = store.search("\"INVLPGB\"", 5).unwrap();
        assert_eq!(hit.len(), 1);
        assert_eq!(hit[0].stored_label, "sw:fixture:doc-1:page:1");
        assert_eq!(hit[0].path, "fixture/reference.txt");
        assert_eq!(hit[0].locator, "page:1");
        assert_eq!(
            hit[0].sha256.as_deref(),
            Some("aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa")
        );
        let opened = store.first_document_reference("doc-1").unwrap().unwrap();
        assert_eq!(opened.stored_label, hit[0].stored_label);
        assert_eq!(opened.stable_label, hit[0].stable_label);
        assert_eq!(opened.sha256, hit[0].sha256);
        let view = store
            .show_label("sw:fixture:doc-1:page:1")
            .unwrap()
            .unwrap();
        assert_eq!(view.pages.len(), 1);
        assert_eq!(view.pages[0].physical_page, Some(1));
        let old = crate::Database::open_read_only(&legacy).unwrap();
        assert_eq!(old.integrity_check().unwrap(), "ok");
        assert_eq!(
            old.query(
                "SELECT count(*) FROM content_fts WHERE content_fts MATCH 'INVLPGB'",
                &[]
            )
            .unwrap()[0]
                .number(0),
            Some(1)
        );
        assert_eq!(
            StudioStore::migrate_legacy(&legacy, &second).unwrap(),
            result
        );
        let second_store = StudioStore::open_read_only(&second).unwrap();
        assert_eq!(second_store.search("\"x2apic\"", 5).unwrap().len(), 1);
        drop(second_store);
        drop(store);
        assert!(StudioStore::migrate_legacy(&legacy, &second).is_err());
        cleanup_sqlite(&legacy);
        cleanup_sqlite(&first);
        cleanup_sqlite(&second);
    }

    #[test]
    fn cancelled_migration_rolls_back_and_removes_new_destination() {
        if !cfg!(windows) {
            return;
        }
        let legacy = legacy_snapshot("cancelled-legacy");
        let destination = temp_path("cancelled");
        let token = CancellationToken::default();
        token.cancel();
        assert!(
            StudioStore::migrate_legacy_with_control(&legacy, &destination, &token, |_| {})
                .is_err()
        );
        assert!(!destination.exists());
        cleanup_sqlite(&legacy);
    }
    #[test]
    fn incremental_index_deduplicates_hash_and_keeps_old_revision() {
        if !cfg!(windows) {
            return;
        }
        let path = temp_path("incremental");
        let _ = fs::remove_file(&path);
        let store = StudioStore::create_empty(&path).unwrap();
        let input = IndexDocument {
            id: "doc-one".into(),
            library_id: "lib".into(),
            path: "manual.pdf".into(),
            name: "manual.pdf".into(),
            format: "pdf".into(),
            source_type: "SOURCE_DOCUMENT".into(),
            document_type: "technical_document".into(),
            sha256: "a".repeat(64),
            size_bytes: 10,
            title: "Manual".into(),
            producer: None,
            revision: Some("1".into()),
            published: None,
            metadata_json: None,
            pages: vec![IndexPage {
                physical_page: Some(1),
                printed_page: Some("i".into()),
                section: Some("Intro".into()),
                locator: Some("PDF p. 1".into()),
                text: "Introduction".into(),
            }],
            chunks: vec![IndexChunk {
                id: "chunk-one".into(),
                label: "studio:doc-one:1".into(),
                locator: "PDF p. 1".into(),
                text: "alpha beta".into(),
            }],
        };
        let (revision, reused) = store.index_document(&input).unwrap();
        assert!(!reused);
        assert_eq!(
            store.index_document(&input).unwrap(),
            (revision.clone(), true)
        );
        assert_eq!(store.counts().unwrap().chunks, 1);
        assert_eq!(store.counts().unwrap().blob_hashes, 1);
        let mut changed = input.clone();
        changed.sha256 = "b".repeat(64);
        changed.revision = Some("2".into());
        changed.chunks[0].id = "chunk-two".into();
        changed.chunks[0].label = "studio:doc-one:2".into();
        let (second_revision, reused) = store.index_document(&changed).unwrap();
        assert!(!reused);
        assert_ne!(revision, second_revision);
        assert_eq!(store.counts().unwrap().revisions, 2);
        assert_eq!(store.counts().unwrap().blob_hashes, 2);
        let hits = store.search("\"alpha\"", 10).unwrap();
        assert_eq!(hits.len(), 2);
        assert_ne!(hits[0].sha256, hits[1].sha256);
        let rollback = store.transaction(|database| {
            database.query("INSERT INTO libraries(id,name) VALUES('transient','Transient')", &[])?;
            database.query("INSERT INTO documents(id,library_id,source_path,name) VALUES('bad','missing','bad','bad')", &[])?;
            Ok(())
        });
        assert!(rollback.is_err());
        assert!(
            store
                .database
                .query("SELECT id FROM libraries WHERE id='transient'", &[])
                .unwrap()
                .is_empty()
        );
        let backup = temp_path("backup");
        let restored = temp_path("restored");
        store.backup_to(&backup).unwrap();
        StudioStore::restore_to(&backup, &restored).unwrap();
        let restored_store = StudioStore::open_read_only(&restored).unwrap();
        assert_eq!(restored_store.counts().unwrap(), store.counts().unwrap());
        assert_eq!(restored_store.integrity_check().unwrap(), "ok");
        assert!(StudioStore::restore_to(&backup, &restored).is_err());
        drop(restored_store);
        drop(store);
        cleanup_sqlite(&path);
        cleanup_sqlite(&backup);
        cleanup_sqlite(&restored);
    }

    #[test]
    fn adjacent_context_stays_inside_current_document_revision() {
        if !cfg!(windows) {
            return;
        }
        let path = temp_path("adjacent-context");
        let _ = fs::remove_file(&path);
        let store = StudioStore::create_empty(&path).unwrap();
        let input = IndexDocument {
            id: "adjacent-doc".into(),
            library_id: "adjacent-lib".into(),
            path: "manual.pdf".into(),
            name: "manual.pdf".into(),
            format: "pdf".into(),
            source_type: "SOURCE_DOCUMENT".into(),
            document_type: "technical_document".into(),
            sha256: "c".repeat(64),
            size_bytes: 100,
            title: "Synthetic manual".into(),
            producer: Some("Fixture".into()),
            revision: Some("rev-1".into()),
            published: None,
            metadata_json: None,
            pages: (1..=3)
                .map(|page| IndexPage {
                    physical_page: Some(page),
                    printed_page: Some(page.to_string()),
                    section: Some("Fixture section".into()),
                    locator: Some(format!("p{page}")),
                    text: format!("page {page}"),
                })
                .collect(),
            chunks: (1..=3)
                .map(|page| IndexChunk {
                    id: format!("adjacent-chunk-{page}"),
                    label: format!("adjacent-label-{page}"),
                    locator: format!("p{page}"),
                    text: format!("evidence chunk {page}"),
                })
                .collect(),
        };
        store.index_document(&input).unwrap();
        let chunks = store
            .list_embedding_chunks(10, 0, Some("adjacent-lib"))
            .unwrap();
        assert_eq!(chunks.len(), 3);
        let neighbors = store
            .adjacent_embedding_chunks(&chunks[1].stable_label, 1, 1, Some("adjacent-lib"))
            .unwrap();
        assert_eq!(neighbors.len(), 3);
        assert_eq!(
            neighbors
                .iter()
                .map(|chunk| chunk.revision.as_deref())
                .collect::<std::collections::BTreeSet<_>>(),
            [Some("rev-1")].into_iter().collect()
        );
        assert!(
            store
                .adjacent_embedding_chunks(&chunks[1].stable_label, 1, 1, Some("other-library"))
                .unwrap()
                .is_empty()
        );
        drop(store);
        cleanup_sqlite(&path);
    }
}
