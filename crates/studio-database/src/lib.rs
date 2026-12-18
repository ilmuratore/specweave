use rusqlite::{Connection, OpenFlags, backup::StepResult, params_from_iter, types::ValueRef};
use std::{
    fs::OpenOptions,
    path::{Path, PathBuf},
    time::Duration,
};
use studio_core::{CancellationToken, Result, StudioError};

fn sqlite_error(error: rusqlite::Error) -> StudioError {
    StudioError(error.to_string())
}

pub mod studio;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct QueryRow {
    values: Vec<Option<String>>,
}

impl QueryRow {
    pub(crate) fn text(&self, index: usize) -> Option<&str> {
        self.values.get(index).and_then(Option::as_deref)
    }

    pub(crate) fn number(&self, index: usize) -> Option<u64> {
        self.text(index).and_then(|value| value.parse().ok())
    }
}

pub(crate) struct Database {
    connection: Connection,
    path: PathBuf,
    read_only: bool,
}

impl Database {
    pub(crate) fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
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

    pub(crate) fn path(&self) -> &Path {
        &self.path
    }

    pub(crate) fn is_read_only(&self) -> Result<Option<bool>> {
        self.connection
            .is_readonly(rusqlite::MAIN_DB)
            .map(Some)
            .map_err(sqlite_error)
    }

    pub(crate) fn sqlite_version() -> String {
        rusqlite::version().to_owned()
    }

    pub(crate) fn legacy_fts5_available(&self) -> bool {
        self.query(
            "SELECT count(*) FROM content_fts WHERE content_fts MATCH 'specweaveftsprobe'",
            &[],
        )
        .is_ok()
            || self
                .query("SELECT count(*) FROM content_fts LIMIT 0", &[])
                .is_ok()
    }

    pub(crate) fn integrity_check(&self) -> Result<String> {
        let rows = self.query("PRAGMA quick_check", &[])?;
        Ok(rows
            .first()
            .and_then(|row| row.text(0))
            .unwrap_or("UNKNOWN")
            .to_owned())
    }

    pub(crate) fn query(&self, sql: &str, parameters: &[&str]) -> Result<Vec<QueryRow>> {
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

    pub(crate) fn query_cancellable(
        &mut self,
        sql: &str,
        parameters: &[&str],
        cancellation: &CancellationToken,
    ) -> Result<Vec<QueryRow>> {
        let progress_cancellation = cancellation.clone();
        self.connection
            .progress_handler(1_000, Some(move || progress_cancellation.is_cancelled()))
            .map_err(sqlite_error)?;
        let result = self.query(sql, parameters);
        let clear_handler = self
            .connection
            .progress_handler(0, None::<fn() -> bool>)
            .map_err(sqlite_error);
        if cancellation.is_cancelled() {
            return Err(StudioError("Operazione annullata".into()));
        }
        clear_handler?;
        result
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackupSummary {
    pub path: PathBuf,
    pub bytes: u64,
}

/// Creates a new, non-overwriting snapshot with SQLite's Online Backup API.
pub(crate) fn backup_to(
    source: impl AsRef<Path>,
    destination: impl AsRef<Path>,
) -> Result<BackupSummary> {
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
    use studio_core::CancellationToken;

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
    fn query_cancellation_interrupts_sqlite_and_clears_the_progress_handler() {
        let path = unique_path("cancel-query-fixture");
        let mut database = Database::open_create(&path).unwrap();
        let cancellation = CancellationToken::default();
        let worker_cancellation = cancellation.clone();
        let canceller = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(5));
            worker_cancellation.cancel();
        });
        let result = database.query_cancellable(
            "WITH RECURSIVE values_to_sum(value) AS (SELECT 0 UNION ALL SELECT value + 1 FROM values_to_sum WHERE value < 100000000) SELECT sum(value) FROM values_to_sum",
            &[],
            &cancellation,
        );
        canceller.join().unwrap();
        assert!(cancellation.is_cancelled());
        assert!(result.is_err());
        assert!(database.query("SELECT 1", &[]).is_ok());
        drop(database);
        cleanup_sqlite(&path);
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
