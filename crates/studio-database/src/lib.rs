use std::{
    ffi::{CStr, CString, c_char, c_int, c_uchar, c_void},
    fs::OpenOptions,
    path::{Path, PathBuf},
    ptr::{self, NonNull},
    thread,
    time::Duration,
};
use studio_core::{
    DocumentMetadata, DocumentView, InventorySummary, PageReference, Result, SourceCount,
    StudioError, stable_label,
};

const SQLITE_OPEN_READONLY: c_int = 0x0000_0001;
const SQLITE_OPEN_READWRITE: c_int = 0x0000_0002;
const SQLITE_OPEN_CREATE: c_int = 0x0000_0004;
const SQLITE_OPEN_URI: c_int = 0x0000_0040;
const SQLITE_ROW: c_int = 100;
const SQLITE_DONE: c_int = 101;
const SQLITE_BUSY: c_int = 5;
const SQLITE_LOCKED: c_int = 6;
const SQLITE_NULL: c_int = 5;

#[cfg(windows)]
#[link(name = "winsqlite3")]
unsafe extern "C" {
    fn sqlite3_open_v2(
        filename: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_errmsg(db: *mut c_void) -> *const c_char;
    fn sqlite3_libversion() -> *const c_char;
    fn sqlite3_compileoption_used(option: *const c_char) -> c_int;
    fn sqlite3_db_readonly(db: *mut c_void, schema: *const c_char) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        sql: *const c_char,
        bytes: c_int,
        stmt: *mut *mut c_void,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_bind_text(
        stmt: *mut c_void,
        index: c_int,
        value: *const c_char,
        bytes: c_int,
        destructor: Option<unsafe extern "C" fn(*mut c_void)>,
    ) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_count(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_type(stmt: *mut c_void, column: c_int) -> c_int;
    fn sqlite3_column_text(stmt: *mut c_void, column: c_int) -> *const c_uchar;
    fn sqlite3_column_bytes(stmt: *mut c_void, column: c_int) -> c_int;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_backup_init(
        destination: *mut c_void,
        destination_name: *const c_char,
        source: *mut c_void,
        source_name: *const c_char,
    ) -> *mut c_void;
    fn sqlite3_backup_step(backup: *mut c_void, pages: c_int) -> c_int;
    fn sqlite3_backup_finish(backup: *mut c_void) -> c_int;
}

#[cfg(all(unix, not(windows)))]
#[link(name = "sqlite3")]
unsafe extern "C" {
    fn sqlite3_open_v2(
        filename: *const c_char,
        db: *mut *mut c_void,
        flags: c_int,
        vfs: *const c_char,
    ) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
    fn sqlite3_errmsg(db: *mut c_void) -> *const c_char;
    fn sqlite3_libversion() -> *const c_char;
    fn sqlite3_compileoption_used(option: *const c_char) -> c_int;
    fn sqlite3_db_readonly(db: *mut c_void, schema: *const c_char) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(
        db: *mut c_void,
        sql: *const c_char,
        bytes: c_int,
        stmt: *mut *mut c_void,
        tail: *mut *const c_char,
    ) -> c_int;
    fn sqlite3_bind_text(
        stmt: *mut c_void,
        index: c_int,
        value: *const c_char,
        bytes: c_int,
        destructor: Option<unsafe extern "C" fn(*mut c_void)>,
    ) -> c_int;
    fn sqlite3_step(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_count(stmt: *mut c_void) -> c_int;
    fn sqlite3_column_type(stmt: *mut c_void, column: c_int) -> c_int;
    fn sqlite3_column_text(stmt: *mut c_void, column: c_int) -> *const c_uchar;
    fn sqlite3_column_bytes(stmt: *mut c_void, column: c_int) -> c_int;
    fn sqlite3_finalize(stmt: *mut c_void) -> c_int;
    fn sqlite3_backup_init(
        destination: *mut c_void,
        destination_name: *const c_char,
        source: *mut c_void,
        source_name: *const c_char,
    ) -> *mut c_void;
    fn sqlite3_backup_step(backup: *mut c_void, pages: c_int) -> c_int;
    fn sqlite3_backup_finish(backup: *mut c_void) -> c_int;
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
    raw: NonNull<c_void>,
    path: PathBuf,
}

impl Database {
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        Self::open(path.as_ref(), SQLITE_OPEN_READONLY)
    }

    fn open_read_write(path: &Path) -> Result<Self> {
        Self::open(path, SQLITE_OPEN_READWRITE | SQLITE_OPEN_URI)
    }

    fn open_create(path: &Path) -> Result<Self> {
        Self::open(
            path,
            SQLITE_OPEN_READWRITE | SQLITE_OPEN_CREATE | SQLITE_OPEN_URI,
        )
    }

    fn open(path: &Path, flags: c_int) -> Result<Self> {
        let filename = CString::new(path.to_string_lossy().as_bytes())
            .map_err(|_| StudioError("Il percorso del database contiene un byte NUL".into()))?;
        let mut raw = ptr::null_mut();
        // SQLite owns the connection after a successful open; the pointer is closed in Drop.
        let code = unsafe { sqlite3_open_v2(filename.as_ptr(), &mut raw, flags, ptr::null()) };
        if code != 0 {
            let message = if raw.is_null() {
                format!("sqlite3_open_v2 error {code}")
            } else {
                error_message(raw)
            };
            if !raw.is_null() {
                unsafe { sqlite3_close(raw) };
            }
            return Err(StudioError(message));
        }
        let raw = NonNull::new(raw)
            .ok_or_else(|| StudioError("SQLite ha restituito una connessione nulla".into()))?;
        let connection = Self {
            raw,
            path: path.to_path_buf(),
        };
        unsafe { sqlite3_busy_timeout(connection.raw.as_ptr(), 3000) };
        if flags == SQLITE_OPEN_READONLY && connection.is_read_only()? != Some(true) {
            return Err(StudioError(
                "La connessione SQLite non risulta read-only".into(),
            ));
        }
        Ok(connection)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn is_read_only(&self) -> Result<Option<bool>> {
        let schema = CString::new("main").expect("literal has no NUL");
        let answer = unsafe { sqlite3_db_readonly(self.raw.as_ptr(), schema.as_ptr()) };
        Ok(match answer {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        })
    }

    pub fn sqlite_version() -> String {
        unsafe { CStr::from_ptr(sqlite3_libversion()) }
            .to_string_lossy()
            .into_owned()
    }

    pub fn fts5_compile_option_present() -> bool {
        let option = CString::new("ENABLE_FTS5").expect("literal has no NUL");
        unsafe { sqlite3_compileoption_used(option.as_ptr()) != 0 }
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
        let technical = self.query("SELECT count(*), coalesce(sum(size_bytes),0) FROM documents WHERE source_type='SOURCE_DOCUMENT'", &[])?;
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
        let sql = CString::new(sql).map_err(|_| StudioError("SQL contiene un byte NUL".into()))?;
        let mut stmt = ptr::null_mut();
        let code = unsafe {
            sqlite3_prepare_v2(
                self.raw.as_ptr(),
                sql.as_ptr(),
                -1,
                &mut stmt,
                ptr::null_mut(),
            )
        };
        if code != 0 {
            return Err(StudioError(error_message(self.raw.as_ptr())));
        }
        let statement = Statement(
            NonNull::new(stmt)
                .ok_or_else(|| StudioError("SQLite non ha preparato la query".into()))?,
        );
        for (index, parameter) in parameters.iter().enumerate() {
            let value = CString::new(parameter.as_bytes())
                .map_err(|_| StudioError("Parametro SQL contiene un byte NUL".into()))?;
            let destructor = unsafe {
                std::mem::transmute::<isize, Option<unsafe extern "C" fn(*mut c_void)>>(-1)
            };
            let code = unsafe {
                sqlite3_bind_text(
                    statement.0.as_ptr(),
                    (index + 1) as c_int,
                    value.as_ptr(),
                    value.as_bytes().len() as c_int,
                    destructor,
                )
            };
            if code != 0 {
                return Err(StudioError(error_message(self.raw.as_ptr())));
            }
        }
        let mut rows = Vec::new();
        loop {
            match unsafe { sqlite3_step(statement.0.as_ptr()) } {
                SQLITE_ROW => {
                    let columns = unsafe { sqlite3_column_count(statement.0.as_ptr()) };
                    let mut values = Vec::with_capacity(columns as usize);
                    for column in 0..columns {
                        if unsafe { sqlite3_column_type(statement.0.as_ptr(), column) }
                            == SQLITE_NULL
                        {
                            values.push(None);
                        } else {
                            let pointer =
                                unsafe { sqlite3_column_text(statement.0.as_ptr(), column) };
                            let length = unsafe {
                                sqlite3_column_bytes(statement.0.as_ptr(), column)
                            }
                            .max(0) as usize;
                            let bytes = if pointer.is_null() {
                                &[][..]
                            } else {
                                unsafe { std::slice::from_raw_parts(pointer, length) }
                            };
                            values.push(Some(String::from_utf8_lossy(bytes).into_owned()));
                        }
                    }
                    rows.push(QueryRow { values });
                }
                SQLITE_DONE => break,
                _ => return Err(StudioError(error_message(self.raw.as_ptr()))),
            }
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

impl Drop for Database {
    fn drop(&mut self) {
        unsafe { sqlite3_close(self.raw.as_ptr()) };
    }
}

struct Statement(NonNull<c_void>);

impl Drop for Statement {
    fn drop(&mut self) {
        unsafe { sqlite3_finalize(self.0.as_ptr()) };
    }
}

fn error_message(db: *mut c_void) -> String {
    let pointer = unsafe { sqlite3_errmsg(db) };
    if pointer.is_null() {
        "Errore SQLite senza messaggio".into()
    } else {
        unsafe { CStr::from_ptr(pointer) }
            .to_string_lossy()
            .into_owned()
    }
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
    let destination = Database::open_read_write(temporary)?;
    let main = CString::new("main").expect("literal has no NUL");
    let backup = unsafe {
        sqlite3_backup_init(
            destination.raw.as_ptr(),
            main.as_ptr(),
            source.raw.as_ptr(),
            main.as_ptr(),
        )
    };
    if backup.is_null() {
        return Err(StudioError(error_message(destination.raw.as_ptr())));
    }
    let mut code = unsafe { sqlite3_backup_step(backup, -1) };
    let mut attempts = 0;
    while code == SQLITE_BUSY || code == SQLITE_LOCKED {
        if attempts >= 100 {
            break;
        }
        thread::sleep(Duration::from_millis(50));
        attempts += 1;
        code = unsafe { sqlite3_backup_step(backup, -1) };
    }
    let finish_code = unsafe { sqlite3_backup_finish(backup) };
    if code != SQLITE_DONE {
        return Err(StudioError(format!(
            "SQLite Online Backup step fallito ({code}): {}",
            error_message(destination.raw.as_ptr())
        )));
    }
    if finish_code != 0 {
        return Err(StudioError(format!(
            "SQLite Online Backup finish fallito ({finish_code}): {}",
            error_message(destination.raw.as_ptr())
        )));
    }
    Ok(())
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
