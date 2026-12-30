//! The searchable index of a code library, stored in SQLite with FTS5: one row per file with its
//! text, and one per piece of a file (function, type, macro or run of lines).

use std::{
    collections::{HashMap, HashSet},
    path::Path,
};

use anyhow::{Context as _, Result, bail};
use sqlez::connection::Connection;

use super::{
    CodeEntry, CodeLibrary, EntryProblem, LicenseClass,
    chunks::{Language, chunks, identifier_words},
    file_license, license_class,
};
use crate::{HIGHLIGHT_END, HIGHLIGHT_START, fts_query, index::fts_any_query, library::sha256_hex};

const MIGRATION_DOMAIN: &str = "specweave_refs";
const MIGRATIONS: &[&str] = &[r#"
    CREATE TABLE entries (
        id TEXT PRIMARY KEY,
        project TEXT NOT NULL,
        commit_id TEXT NOT NULL,
        license TEXT NOT NULL,
        class TEXT NOT NULL,
        -- The paths and the version of the indexer the entry was indexed with: when either
        -- changes, the entry is indexed again.
        paths TEXT NOT NULL,
        indexer INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE files (
        id INTEGER PRIMARY KEY,
        entry TEXT NOT NULL,
        path TEXT NOT NULL,
        language TEXT NOT NULL,
        -- The license the file declares, if it declares one.
        license TEXT,
        -- The class of the entry, or copyleft when the file declares a license that is not
        -- permissive: roles limited to permissive code never see such a file.
        class TEXT NOT NULL,
        sha256 TEXT NOT NULL,
        lines INTEGER NOT NULL,
        content TEXT NOT NULL,
        UNIQUE (entry, path)
    ) STRICT;
    CREATE TABLE chunks (
        id INTEGER PRIMARY KEY,
        file INTEGER NOT NULL,
        kind TEXT NOT NULL,
        name TEXT,
        start_line INTEGER NOT NULL,
        end_line INTEGER NOT NULL,
        words TEXT NOT NULL,
        body TEXT NOT NULL
    ) STRICT;
    CREATE INDEX chunks_by_file ON chunks (file, start_line);
    CREATE VIRTUAL TABLE chunks_fts USING fts5(
        name,
        words,
        body,
        content = 'chunks',
        content_rowid = 'id',
        tokenize = 'unicode61 remove_diacritics 2'
    );
    CREATE TRIGGER chunks_after_insert AFTER INSERT ON chunks BEGIN
        INSERT INTO chunks_fts (rowid, name, words, body)
        VALUES (new.id, coalesce(new.name, ''), new.words, new.body);
    END;
    CREATE TRIGGER chunks_after_delete AFTER DELETE ON chunks BEGIN
        INSERT INTO chunks_fts (chunks_fts, rowid, name, words, body)
        VALUES ('delete', old.id, coalesce(old.name, ''), old.words, old.body);
    END;
    CREATE TABLE problems (
        entry TEXT PRIMARY KEY,
        problem TEXT NOT NULL
    ) STRICT;
"#];

/// Raised when the pieces or the files indexed change, so that every entry is indexed again.
const INDEXER_VERSION: u32 = 1;
/// Files past this size are not indexed: they are generated tables or data, not code to read.
const MAX_FILE_BYTES: u64 = 1 << 20;
const SNIPPET_TOKENS: i32 = 24;
/// The most lines one read returns, so that it does not fill the context window.
pub const MAX_READ_LINES: u32 = 400;

/// The index of one code library.
pub struct CodeIndex {
    connection: Connection,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeQuery {
    pub text: String,
    /// Only this entry, if given.
    pub entry: Option<String>,
    /// The least strict class the reader may see: `Permissive` hides copyleft code.
    pub max_class: LicenseClass,
    pub limit: usize,
    /// Whether a piece with any of the words matches, ranked by how well it matches, rather than
    /// only a piece with all of them.
    pub any_word: bool,
}

/// One piece of code that matches a search.
#[derive(Clone, Debug, PartialEq)]
pub struct CodeHit {
    pub entry: String,
    pub project: String,
    pub commit: String,
    pub path: String,
    pub kind: String,
    pub name: Option<String>,
    pub start_line: u32,
    pub end_line: u32,
    pub class: LicenseClass,
    pub snippet: String,
    /// Whether the piece is named exactly as the query.
    pub exact: bool,
    /// The bm25 rank of the match, lower is better: it orders the hits of several indexes
    /// together.
    pub rank: f64,
}

impl CodeHit {
    pub fn citation(&self) -> String {
        code_citation(
            &self.entry,
            &self.commit,
            &self.path,
            self.start_line,
            self.end_line,
        )
    }
}

/// A whole file of the index, as the contamination check compares it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedCodeFile {
    pub entry: String,
    pub commit: String,
    pub path: String,
    pub class: LicenseClass,
    pub content: String,
}

/// Lines of one file, as read by `refs_read`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeExcerpt {
    pub entry: String,
    pub project: String,
    pub commit: String,
    pub path: String,
    pub class: LicenseClass,
    pub start_line: u32,
    pub end_line: u32,
    /// The lines of the whole file.
    pub lines: u32,
    /// The piece of the file the excerpt starts in, if it is a function, type or macro.
    pub enclosing: Option<(String, Option<String>, u32, u32)>,
    pub text: String,
}

impl CodeExcerpt {
    pub fn citation(&self) -> String {
        code_citation(
            &self.entry,
            &self.commit,
            &self.path,
            self.start_line,
            self.end_line,
        )
    }
}

/// `id@commit:path:start-end`, with the full commit so that the citation stays valid when the
/// library moves to another commit.
pub fn code_citation(entry: &str, commit: &str, path: &str, start: u32, end: u32) -> String {
    if start == end {
        format!("{entry}@{commit}:{path}:{start}")
    } else {
        format!("{entry}@{commit}:{path}:{start}-{end}")
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeUpdateReport {
    pub indexed: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub problems: usize,
    pub cancelled: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CodeIndexStatus {
    pub entries: usize,
    pub files: usize,
    pub chunks: usize,
    /// Entries that are not indexed, with the reason.
    pub problems: Vec<(String, String)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeUpdateProgress {
    pub done: usize,
    pub total: usize,
    pub current: String,
}

struct IndexedEntry {
    commit: String,
    license: String,
    class: String,
    paths: String,
    indexer: u32,
}

impl CodeIndex {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)
                .with_context(|| format!("creating {}", parent.display()))?;
        }
        let uri = path
            .to_str()
            .with_context(|| format!("{} is not valid UTF-8", path.display()))?;
        let connection = Connection::open_file(uri);
        // `open_file` falls back to an in-memory database when the file cannot be opened.
        if !connection.persistent() {
            bail!("cannot open the code index {}", path.display());
        }
        Self::migrate(connection)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::migrate(Connection::open_memory(None))
    }

    fn migrate(connection: Connection) -> Result<Self> {
        connection.migrate(MIGRATION_DOMAIN, MIGRATIONS, &mut |_, _, _| false)?;
        Ok(Self { connection })
    }

    /// Brings the index in line with `library`. An entry whose copy is missing, at another
    /// commit or without one of its paths is taken out of the index, so that no citation names a
    /// commit the code did not come from. Each entry is committed on its own.
    pub fn update(
        &self,
        library: &CodeLibrary,
        cancelled: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(CodeUpdateProgress),
    ) -> Result<CodeUpdateReport> {
        let indexed = self.indexed_entries()?;
        let entries = library.entries();
        let mut report = CodeUpdateReport::default();

        let known: HashSet<&str> = entries
            .iter()
            .map(|entry| entry.id.as_str())
            .chain(
                library
                    .rejected()
                    .iter()
                    .map(|rejected| rejected.id.as_str()),
            )
            .collect();
        let stale_problems = self
            .connection
            .select::<String>("SELECT entry FROM problems")?()?;
        for id in indexed.keys().filter(|id| !known.contains(id.as_str())) {
            self.connection
                .with_savepoint("remove_entry", || self.remove_entry(id))?;
            report.removed += 1;
        }
        for id in stale_problems
            .iter()
            .filter(|id| !known.contains(id.as_str()))
        {
            self.set_problem(id, None)?;
        }
        for rejected in library.rejected() {
            self.connection.with_savepoint("rejected_entry", || {
                self.remove_entry(&rejected.id)?;
                self.set_problem(&rejected.id, Some(&rejected.reason))
            })?;
            report.problems += 1;
        }

        for (done, entry) in entries.iter().enumerate() {
            if cancelled() {
                report.cancelled = true;
                break;
            }
            progress(CodeUpdateProgress {
                done,
                total: entries.len(),
                current: entry.id.clone(),
            });
            let paths = serde_json::to_string(&entry.paths)?;
            let unchanged = indexed.get(&entry.id).is_some_and(|indexed| {
                indexed.commit == entry.commit
                    && indexed.license == entry.license
                    && indexed.class == entry.class.as_str()
                    && indexed.paths == paths
                    && indexed.indexer == INDEXER_VERSION
            });
            let check = library.check(entry)?;
            let blocking: Vec<String> = check
                .problems
                .iter()
                .filter(|problem| !matches!(problem, EntryProblem::FileLicense { .. }))
                .map(ToString::to_string)
                .collect();
            if !blocking.is_empty() {
                self.connection.with_savepoint("entry_problem", || {
                    self.remove_entry(&entry.id)?;
                    self.set_problem(&entry.id, Some(&blocking.join("; ")))
                })?;
                report.problems += 1;
                continue;
            }
            if unchanged {
                self.set_problem(&entry.id, None)?;
                report.unchanged += 1;
                continue;
            }
            let Some(files) = read_entry(library, entry, cancelled)? else {
                report.cancelled = true;
                break;
            };
            self.connection.with_savepoint("index_entry", || {
                self.remove_entry(&entry.id)?;
                self.insert_entry(entry, &paths, &files)?;
                self.set_problem(&entry.id, None)
            })?;
            report.indexed += 1;
        }
        Ok(report)
    }

    fn insert_entry(&self, entry: &CodeEntry, paths: &str, files: &[EntryFile]) -> Result<()> {
        self.connection
            .exec_bound::<(&str, &str, &str, &str, &str, &str, u32)>(
                "INSERT INTO entries (id, project, commit_id, license, class, paths, indexer)
                 VALUES (?, ?, ?, ?, ?, ?, ?)",
            )?((
            &entry.id,
            &entry.project,
            &entry.commit,
            &entry.license,
            entry.class.as_str(),
            paths,
            INDEXER_VERSION,
        ))?;
        for file in files {
            let file_id = self.connection.select_row_bound::<(
                &str,
                &str,
                &str,
                Option<&str>,
                &str,
                &str,
                u32,
                &str,
            ), i64>(
                "INSERT INTO files (entry, path, language, license, class, sha256, lines, content)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?) RETURNING id",
            )?((
                &entry.id,
                &file.path,
                file.language.as_str(),
                file.license.as_deref(),
                file.class.as_str(),
                &sha256_hex(file.text.as_bytes()),
                file.lines,
                &file.text,
            ))?
            .context("inserting a file")?;
            let lines: Vec<&str> = file.text.lines().collect();
            for chunk in chunks(file.language, &file.text) {
                let first = (chunk.start_line as usize).saturating_sub(1);
                let last = (chunk.end_line as usize).min(lines.len());
                let body = lines.get(first..last).unwrap_or_default().join("\n");
                self.connection
                    .exec_bound::<(i64, &str, Option<&str>, u32, u32, &str, &str)>(
                        "INSERT INTO chunks (file, kind, name, start_line, end_line, words, body)
                         VALUES (?, ?, ?, ?, ?, ?, ?)",
                    )?((
                    file_id,
                    chunk.kind,
                    chunk.name.as_deref(),
                    chunk.start_line,
                    chunk.end_line,
                    &identifier_words(&body),
                    &body,
                ))?;
            }
        }
        Ok(())
    }

    fn remove_entry(&self, id: &str) -> Result<()> {
        for statement in [
            "DELETE FROM chunks WHERE file IN (SELECT id FROM files WHERE entry = ?)",
            "DELETE FROM files WHERE entry = ?",
            "DELETE FROM entries WHERE id = ?",
        ] {
            self.connection.exec_bound::<&str>(statement)?(id)?;
        }
        Ok(())
    }

    fn set_problem(&self, id: &str, problem: Option<&str>) -> Result<()> {
        match problem {
            Some(problem) => self.connection.exec_bound::<(&str, &str)>(
                "INSERT INTO problems (entry, problem) VALUES (?, ?)
                 ON CONFLICT (entry) DO UPDATE SET problem = excluded.problem",
            )?((id, problem)),
            None => self
                .connection
                .exec_bound::<&str>("DELETE FROM problems WHERE entry = ?")?(id),
        }
    }

    fn indexed_entries(&self) -> Result<HashMap<String, IndexedEntry>> {
        let rows = self
            .connection
            .select::<(String, String, String, String, String, u32)>(
                "SELECT id, commit_id, license, class, paths, indexer FROM entries",
            )?()?;
        Ok(rows
            .into_iter()
            .map(|(id, commit, license, class, paths, indexer)| {
                (
                    id,
                    IndexedEntry {
                        commit,
                        license,
                        class,
                        paths,
                        indexer,
                    },
                )
            })
            .collect())
    }

    pub fn status(&self) -> Result<CodeIndexStatus> {
        let count = |table: &str| -> Result<usize> {
            Ok(self
                .connection
                .select_row::<usize>(&format!("SELECT count(*) FROM {table}"))?()?
            .unwrap_or(0))
        };
        let problems = self
            .connection
            .select::<(String, String)>("SELECT entry, problem FROM problems ORDER BY entry")?(
        )?;
        Ok(CodeIndexStatus {
            entries: count("entries")?,
            files: count("files")?,
            chunks: count("chunks")?,
            problems,
        })
    }

    /// The pieces of code that match `query`, best first. A function, type or macro named exactly
    /// as the query comes first; then a match in a name counts most, then one in the words of the
    /// identifiers, then one in the text.
    pub fn search(&self, query: &CodeQuery) -> Result<Vec<CodeHit>> {
        let words = if query.any_word {
            fts_any_query(&query.text)
        } else {
            fts_query(&query.text)
        };
        let Some(fts_query) = words else {
            return Ok(Vec::new());
        };
        let limit = u32::try_from(query.limit).unwrap_or(u32::MAX);
        let rows = self
            .connection
            .select_bound::<(&str, Option<&str>, bool, u32, &str), (
                (String, String, String, String, String, Option<String>),
                (u32, u32, String, String, bool, f64),
            )>(&format!(
                "SELECT e.id, e.project, e.commit_id, f.path, c.kind, c.name, c.start_line,
                    c.end_line, f.class,
                    snippet(chunks_fts, 2, char({start}), char({end}), '…', {SNIPPET_TOKENS}),
                    coalesce(c.name = ?5 COLLATE NOCASE, 0),
                    bm25(chunks_fts, 10.0, 2.0, 1.0)
             FROM chunks_fts
             JOIN chunks c ON c.id = chunks_fts.rowid
             JOIN files f ON f.id = c.file
             JOIN entries e ON e.id = f.entry
             WHERE chunks_fts MATCH ?1
               AND (?2 IS NULL OR e.id = ?2)
               AND (?3 OR f.class = 'permissive')
             ORDER BY 11 DESC, 12
             LIMIT ?4",
                start = HIGHLIGHT_START as u32,
                end = HIGHLIGHT_END as u32,
            ))?((
            &fts_query,
            query.entry.as_deref(),
            query.max_class == LicenseClass::Copyleft,
            limit,
            query.text.trim(),
        ))?;
        rows.into_iter()
            .map(
                |(
                    (entry, project, commit, path, kind, name),
                    (start_line, end_line, class, snippet, exact, rank),
                )| {
                    Ok(CodeHit {
                        class: parse_class(&class)?,
                        entry,
                        project,
                        commit,
                        path,
                        kind,
                        name,
                        start_line,
                        end_line,
                        snippet,
                        exact,
                        rank,
                    })
                },
            )
            .collect()
    }

    /// The files the reader may see, by `max_class`, of the entries named in `entries`, or of
    /// every entry.
    pub fn files(
        &self,
        entries: Option<&[String]>,
        max_class: LicenseClass,
    ) -> Result<Vec<IndexedCodeFile>> {
        let rows = self
            .connection
            .select::<(String, String, String, String, String)>(
                "SELECT f.entry, e.commit_id, f.path, f.class, f.content
             FROM files f JOIN entries e ON e.id = f.entry
             ORDER BY f.entry, f.path",
            )?()?;
        let mut files = Vec::new();
        for (entry, commit, path, class, content) in rows {
            let class = parse_class(&class)?;
            if class > max_class || entries.is_some_and(|entries| !entries.contains(&entry)) {
                continue;
            }
            files.push(IndexedCodeFile {
                entry,
                commit,
                path,
                class,
                content,
            });
        }
        Ok(files)
    }

    /// Lines `start`..=`end` of a file, at most [`MAX_READ_LINES`]; with no `end`, the whole piece
    /// that `start` is in. A file the reader may not see is reported as not indexed.
    pub fn read(
        &self,
        entry: &str,
        path: &str,
        start: u32,
        end: Option<u32>,
        max_class: LicenseClass,
    ) -> Result<Option<CodeExcerpt>> {
        let row = self
            .connection
            .select_row_bound::<(&str, &str), (i64, String, String, String, u32, String)>(
                "SELECT f.id, e.project, e.commit_id, f.class, f.lines, f.content
             FROM files f JOIN entries e ON e.id = f.entry
             WHERE f.entry = ? AND f.path = ?",
            )?((entry, path))?;
        let Some((file, project, commit, class, lines, content)) = row else {
            return Ok(None);
        };
        let class = parse_class(&class)?;
        if class > max_class {
            return Ok(None);
        }
        if lines == 0 {
            return Ok(Some(CodeExcerpt {
                entry: entry.to_string(),
                project,
                commit,
                path: path.to_string(),
                class,
                start_line: 0,
                end_line: 0,
                lines,
                enclosing: None,
                text: String::new(),
            }));
        }
        let start = start.clamp(1, lines);
        let enclosing = self
            .connection
            .select_row_bound::<(i64, u32), (String, Option<String>, u32, u32)>(
                "SELECT kind, name, start_line, end_line FROM chunks
                 WHERE file = ? AND start_line <= ?2 AND end_line >= ?2
                 ORDER BY start_line DESC LIMIT 1",
            )?((file, start))?;
        // With no end, the whole piece that the line is in.
        let (start, end) = match (end, &enclosing) {
            (Some(end), _) => (start, end.max(start)),
            (None, Some((_, _, piece_start, piece_end))) => (*piece_start, *piece_end),
            (None, None) => (start, start),
        };
        let end = end.min(lines).min(start + MAX_READ_LINES - 1);
        let text = content
            .lines()
            .skip(start as usize - 1)
            .take((end - start + 1) as usize)
            .collect::<Vec<_>>()
            .join("\n");
        Ok(Some(CodeExcerpt {
            entry: entry.to_string(),
            project,
            commit,
            path: path.to_string(),
            class,
            start_line: start,
            end_line: end,
            lines,
            enclosing: enclosing.filter(|(kind, _, _, _)| kind != "lines"),
            text,
        }))
    }
}

struct EntryFile {
    path: String,
    language: Language,
    license: Option<String>,
    class: LicenseClass,
    lines: u32,
    text: String,
}

/// The text files of `entry`, with the class each one has. Binary files, files that are not
/// UTF-8 and files past [`MAX_FILE_BYTES`] are left out. `None` if the update was cancelled.
fn read_entry(
    library: &CodeLibrary,
    entry: &CodeEntry,
    cancelled: &dyn Fn() -> bool,
) -> Result<Option<Vec<EntryFile>>> {
    let directory = library.entry_dir(entry);
    let mut files = Vec::new();
    for path in library.entry_files(entry)? {
        if cancelled() {
            return Ok(None);
        }
        let metadata =
            std::fs::metadata(&path).with_context(|| format!("reading {}", path.display()))?;
        if metadata.len() > MAX_FILE_BYTES {
            continue;
        }
        let bytes = std::fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        if bytes.contains(&0) {
            continue;
        }
        let Ok(text) = String::from_utf8(bytes) else {
            continue;
        };
        let relative = super::display_path(&directory, &path);
        let license = file_license(&path)?;
        // A file that declares a license is as strict as that license, and never less strict
        // than its entry; an unknown license counts as copyleft.
        let class = match license.as_deref() {
            None => entry.class,
            Some(license) => license_class(license)
                .unwrap_or(LicenseClass::Copyleft)
                .max(entry.class),
        };
        files.push(EntryFile {
            language: Language::of(&relative),
            lines: u32::try_from(text.lines().count()).unwrap_or(u32::MAX),
            path: relative,
            license,
            class,
            text,
        });
    }
    Ok(Some(files))
}

fn parse_class(class: &str) -> Result<LicenseClass> {
    match class {
        "permissive" => Ok(LicenseClass::Permissive),
        "copyleft" => Ok(LicenseClass::Copyleft),
        other => bail!("unknown license class {other} in the code index"),
    }
}

#[cfg(test)]
mod tests;
