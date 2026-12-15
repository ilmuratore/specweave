use rusqlite::{Connection, OpenFlags, backup::StepResult, params_from_iter, types::ValueRef};
use std::{
    fs::OpenOptions,
    path::{Path, PathBuf},
    time::Duration,
};
use studio_core::{
    DocumentMetadata, DocumentView, InventorySummary, PageReference, Result, SourceCount,
    StudioError, stable_label,
};

fn sqlite_error(error: rusqlite::Error) -> StudioError {
    StudioError(error.to_string())
}

pub mod studio;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryRow {
    values: Vec<Option<String>>,
}

impl QueryRow {
    pub fn text(&self, index: usize) -> Option<&str> {
        self.values.get(index).and_then(Option::as_deref)
    }

    pub fn number(&self, index: usize) -> Option<u64> {
        self.text(index).and_then(|value| value.parse().ok())
    }
}

pub struct Database {
    connection: Connection,
    path: PathBuf,
    read_only: bool,
}

impl Database {
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        Self::open(path.as_ref(), OpenFlags::SQLITE_OPEN_READ_ONLY, true)
    }

    fn open_read_write(path: &Path) -> Result<Self> {
        Self::open(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_URI,
            false,
        )
    }

    fn open_create(path: &Path) -> Result<Self> {
        Self::open(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_CREATE
                | OpenFlags::SQLITE_OPEN_URI,
            false,
        )
    }

    fn open(path: &Path, open_flags: OpenFlags, read_only: bool) -> Result<Self> {
        let connection = Connection::open_with_flags(path, open_flags).map_err(sqlite_error)?;
        connection
            .busy_timeout(Duration::from_secs(3))
            .map_err(sqlite_error)?;
        let database = Self {
            connection,
            path: path.to_path_buf(),
            read_only,
        };
        if database.read_only && database.is_read_only()? != Some(true) {
            return Err(StudioError(
                "La connessione SQLite non risulta read-only".into(),
            ));
        }
        Ok(database)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_read_only(&self) -> Result<Option<bool>> {
        self.connection
            .is_readonly(rusqlite::MAIN_DB)
            .map(Some)
            .map_err(sqlite_error)
    }

    pub fn sqlite_version() -> String {
        rusqlite::version().to_owned()
    }

    pub fn fts5_compile_option_present() -> bool {
        Connection::open_in_memory()
            .and_then(|connection| {
                connection.query_row(
                    "SELECT sqlite_compileoption_used('ENABLE_FTS5')",
                    [],
                    |row| row.get::<_, bool>(0),
                )
            })
            .unwrap_or(false)
    }

    pub fn fts5_available(&self) -> bool {
        self.query(
            "SELECT count(*) FROM content_fts WHERE content_fts MATCH 'specweaveftsprobe'",
            &[],
        )
        .is_ok()
            || self
                .query("SELECT count(*) FROM content_fts LIMIT 0", &[])
                .is_ok()
    }

    pub fn integrity_check(&self) -> Result<String> {
        let rows = self.query("PRAGMA quick_check", &[])?;
        Ok(rows
            .first()
            .and_then(|row| row.text(0))
            .unwrap_or("UNKNOWN")
            .to_owned())
    }

    pub fn inventory_summary(&self) -> Result<InventorySummary> {
        let schema_version = self
            .query("SELECT value FROM meta WHERE key='schema_version'", &[])
            .ok()
            .and_then(|rows| rows.first().and_then(|row| row.text(0)).map(str::to_owned));
        let records = self.query("SELECT count(*) FROM documents", &[])?[0]
            .number(0)
            .unwrap_or(0);
        let technical = self.query("SELECT count(*), coalesce(sum(r.size_bytes),0) FROM documents d LEFT JOIN document_revisions r ON r.id=d.current_revision_id WHERE d.source_type='SOURCE_DOCUMENT'", &[])?;
        let technical_sources = technical[0].number(0).unwrap_or(0);
        let bytes = self.query("SELECT coalesce(sum(size_bytes),0) FROM documents WHERE source_type IN ('SOURCE_DOCUMENT','SOURCE_METADATA')", &[])?[0].number(0).unwrap_or(0);
        let grouped = self.query("SELECT source_type,count(*),coalesce(sum(size_bytes),0) FROM documents GROUP BY source_type ORDER BY source_type", &[])?;
        let source_types = grouped
            .iter()
            .map(|row| SourceCount {
                source_type: row.text(0).unwrap_or("UNKNOWN").to_owned(),
                count: row.number(1).unwrap_or(0),
                bytes: row.number(2).unwrap_or(0),
            })
            .collect();
        let pages = self.query("SELECT count(*) FROM pages", &[])?[0]
            .number(0)
            .unwrap_or(0);
        let chunks = self.query("SELECT count(*) FROM chunks", &[])?[0]
            .number(0)
            .unwrap_or(0);
        Ok(InventorySummary {
            schema_version,
            sqlite_version: Self::sqlite_version(),
            database_read_only: self.is_read_only()? == Some(true),
            source_types,
            records,
            technical_sources,
            bytes,
            pages,
            chunks,
        })
    }

    pub fn document(&self, reference: &str) -> Result<Option<DocumentMetadata>> {
        let rows = self.query(
            "SELECT id,path,name,format,size_bytes,sha256,source_type,title,producer,publication_id,revision,published,architecture,family,doc_type,license,restrictions,status,metadata_json FROM documents WHERE id=?1 OR path=?1 LIMIT 1",
            &[reference],
        )?;
        Ok(rows.first().map(document_from_row))
    }

    pub fn document_by_label(&self, reference: &str) -> Result<Option<DocumentView>> {
        let mut candidates = self.query(
            "SELECT d.id,d.path,d.name,d.format,d.size_bytes,d.sha256,d.source_type,d.title,d.producer,d.publication_id,d.revision,d.published,d.architecture,d.family,d.doc_type,d.license,d.restrictions,d.status,d.metadata_json,c.label,c.locator,c.text FROM chunks c JOIN documents d ON d.id=c.document_id WHERE c.label=?1 LIMIT 1",
            &[reference],
        )?;
        if candidates.is_empty() {
            candidates = self.query(
                "SELECT d.id,d.path,d.name,d.format,d.size_bytes,d.sha256,d.source_type,d.title,d.producer,d.publication_id,d.revision,d.published,d.architecture,d.family,d.doc_type,d.license,d.restrictions,d.status,d.metadata_json,f.label,f.locator,f.text FROM content_fts f JOIN documents d ON d.path=f.path WHERE f.label=?1 LIMIT 1",
                &[reference],
            )?;
        }
        if candidates.is_empty() {
            let parts: Vec<_> = reference.splitn(4, ':').collect();
            if parts.len() == 4 {
                let possible = self.query(
                    "SELECT d.id,d.path,d.name,d.format,d.size_bytes,d.sha256,d.source_type,d.title,d.producer,d.publication_id,d.revision,d.published,d.architecture,d.family,d.doc_type,d.license,d.restrictions,d.status,d.metadata_json,c.label,c.locator,c.text FROM chunks c JOIN documents d ON d.id=c.document_id WHERE d.id=?1",
                    &[parts[1]],
                )?;
                candidates = possible
                    .into_iter()
                    .filter(|row| {
                        stable_label(
                            row.text(0).unwrap_or(""),
                            row.text(20).unwrap_or(""),
                            row.text(19).unwrap_or(""),
                        ) == reference
                    })
                    .take(1)
                    .collect();
            }
        }
        let Some(row) = candidates.first() else {
            return Ok(None);
        };
        let metadata = document_from_row_prefix(row);
        let stored_label = row.text(19).unwrap_or_default().to_owned();
        let locator = row.text(20).unwrap_or_default().to_owned();
        let excerpt = row.text(21).unwrap_or_default().to_owned();
        let pages = self.query(
            "SELECT page_physical,page_printed,section,locator FROM pages WHERE document_id=?1 AND locator=?2 ORDER BY page_physical",
            &[&metadata.id, &locator],
        )?.iter().map(|page| PageReference {
            physical_page: page.number(0),
            printed_page: page.text(1).map(str::to_owned),
            section: page.text(2).map(str::to_owned),
            locator: page.text(3).unwrap_or_default().to_owned(),
        }).collect();
        Ok(Some(DocumentView {
            metadata,
            stored_label,
            locator,
            excerpt,
            pages,
        }))
    }

    pub fn query(&self, sql: &str, parameters: &[&str]) -> Result<Vec<QueryRow>> {
        let mut statement = self.connection.prepare(sql).map_err(sqlite_error)?;
        let params = params_from_iter(parameters.iter().copied());
        if statement.column_count() == 0 {
            statement.execute(params).map_err(sqlite_error)?;
            return Ok(Vec::new());
        }
        let mut result = statement.query(params).map_err(sqlite_error)?;
        let mut rows = Vec::new();
        while let Some(row) = result.next().map_err(sqlite_error)? {
            let mut values = Vec::with_capacity(row.as_ref().column_count());
            for column in 0..row.as_ref().column_count() {
                let value = match row.get_ref(column).map_err(sqlite_error)? {
                    ValueRef::Null => None,
                    ValueRef::Integer(value) => Some(value.to_string()),
                    ValueRef::Real(value) => Some(value.to_string()),
                    ValueRef::Text(value) | ValueRef::Blob(value) => {
                        Some(String::from_utf8_lossy(value).into_owned())
                    }
                };
                values.push(value);
            }
            rows.push(QueryRow { values });
        }
        Ok(rows)
    }
}

fn document_from_row(row: &QueryRow) -> DocumentMetadata {
    DocumentMetadata {
        id: row.text(0).unwrap_or_default().to_owned(),
        path: row.text(1).unwrap_or_default().to_owned(),
        name: row.text(2).unwrap_or_default().to_owned(),
        format: row.text(3).map(str::to_owned),
        size_bytes: row.number(4),
        sha256: row.text(5).map(str::to_owned),
        source_type: row.text(6).map(str::to_owned),
        title: row.text(7).unwrap_or_default().to_owned(),
        producer: row.text(8).unwrap_or_default().to_owned(),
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

fn document_from_row_prefix(row: &QueryRow) -> DocumentMetadata {
    document_from_row(row)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupSummary {
    pub path: PathBuf,
    pub bytes: u64,
}

/// Creates a new, non-overwriting snapshot with SQLite's Online Backup API.
pub fn backup_to(source: impl AsRef<Path>, destination: impl AsRef<Path>) -> Result<BackupSummary> {
    let source = Database::open_read_only(source)?;
    let destination = destination.as_ref();
    if destination.exists() {
        return Err(StudioError(format!(
            "La destinazione esiste già: {}",
            destination.display()
        )));
    }
    let parent = destination
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));
    std::fs::create_dir_all(parent)?;
    let filename = destination
        .file_name()
        .ok_or_else(|| StudioError("Percorso destinazione senza nome file".into()))?;
    let mut temporary = PathBuf::from(parent);
    temporary.push(format!(
        "{}.tmp-{}",
        filename.to_string_lossy(),
        std::process::id()
    ));
    if temporary.exists() {
        return Err(StudioError(format!(
            "File temporaneo backup già presente: {}",
            temporary.display()
        )));
    }
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&temporary)?;
    let outcome = backup_inner(&source, &temporary);
    if let Err(error) = outcome {
        let _ = std::fs::remove_file(&temporary);
        return Err(error);
    }
    std::fs::rename(&temporary, destination)?;
    let bytes = std::fs::metadata(destination)?.len();
    Ok(BackupSummary {
        path: destination.to_path_buf(),
        bytes,
    })
}

fn backup_inner(source: &Database, temporary: &Path) -> Result<()> {
    let mut destination = Database::open_create(temporary)?;
    let backup = rusqlite::backup::Backup::new(&source.connection, &mut destination.connection)
        .map_err(sqlite_error)?;
    let mut contention = 0;
    loop {
        match backup.step(128).map_err(sqlite_error)? {
            StepResult::Done => return Ok(()),
            StepResult::More => contention = 0,
            StepResult::Busy | StepResult::Locked => {
                contention += 1;
                if contention >= 100 {
                    return Err(StudioError(
                        "SQLite backup remained busy after bounded retries".into(),
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                return Err(StudioError(
                    "SQLite backup returned an unknown step status".into(),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Database, backup_to};
    use std::{
        fs,
        path::PathBuf,
        process,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn unique_path(name: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!(
            "studio-database-{name}-{}-{stamp}.sqlite3",
            process::id()
        ))
    }

    fn synthetic_fts_database(name: &str) -> PathBuf {
        let path = unique_path(name);
        let database = Database::open_create(&path).unwrap();
        database
            .query(
                "CREATE VIRTUAL TABLE content_fts USING fts5(label UNINDEXED,path UNINDEXED,locator UNINDEXED,text)",
                &[],
            )
            .unwrap();
        database
            .query(
                "INSERT INTO content_fts VALUES('sw:fixture:doc:page_1','fixture/reference.md','page:1','Synthetic INVLPGB fixture')",
                &[],
            )
            .unwrap();
        drop(database);
        path
    }

    fn cleanup_sqlite(path: &std::path::Path) {
        let _ = fs::remove_file(path);
        let _ = fs::remove_file(format!("{}-wal", path.display()));
        let _ = fs::remove_file(format!("{}-shm", path.display()));
    }

    #[test]
    fn opens_database_read_only_and_queries_fts5() {
        let source = synthetic_fts_database("read-only-fixture");
        let db = Database::open_read_only(&source).unwrap();
        assert_eq!(db.is_read_only().unwrap(), Some(true));
        let hits = db
            .query(
                "SELECT label FROM content_fts WHERE content_fts MATCH ? LIMIT 1",
                &["INVLPGB"],
            )
            .unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].text(0), Some("sw:fixture:doc:page_1"));
        assert_eq!(
            db.query("PRAGMA quick_check", &[]).unwrap()[0].text(0),
            Some("ok")
        );
        drop(db);
        cleanup_sqlite(&source);
    }

    #[test]
    fn online_backup_preserves_fts_rows_and_refuses_overwrite() {
        let source = synthetic_fts_database("backup-fixture");
        let target = unique_path("backup");
        let summary = backup_to(&source, &target).unwrap();
        let copy = Database::open_read_only(&summary.path).unwrap();
        assert_eq!(
            copy.query(
                "SELECT count(*) FROM content_fts WHERE content_fts MATCH ?",
                &["INVLPGB"]
            )
            .unwrap()[0]
                .number(0),
            Some(1)
        );
        assert!(backup_to(&source, &target).is_err());
        drop(copy);
        cleanup_sqlite(&target);
        cleanup_sqlite(&source);
    }
}
