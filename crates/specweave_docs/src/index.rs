use std::{
    collections::{BTreeMap, HashMap, HashSet},
    path::Path,
};

use anyhow::{Context as _, Result, bail};
use sqlez::connection::Connection;

use crate::{
    library::{FileProblem, Library, Source, SourceKind, sha256_hex, verify_file},
    llm::{Rerank, VECTOR_DIMENSIONS},
    markdown,
    paragraphs::{Paragraph, ParagraphKind, document_paragraphs},
    pdf::{Bookmark, PdfEngine},
};

const MIGRATION_DOMAIN: &str = "specweave_docs";
const MIGRATIONS: &[&str] = &[
    r#"
    CREATE TABLE documents (
        key TEXT PRIMARY KEY,
        kind TEXT NOT NULL,
        title TEXT NOT NULL,
        revision TEXT NOT NULL,
        sha256 TEXT NOT NULL,
        vendor TEXT,
        set_name TEXT,
        document_kind TEXT,
        relevance TEXT,
        pages INTEGER NOT NULL
    ) STRICT;
    CREATE TABLE pages (
        id INTEGER PRIMARY KEY,
        document TEXT NOT NULL,
        number INTEGER NOT NULL,
        section TEXT,
        body TEXT NOT NULL,
        UNIQUE (document, number)
    ) STRICT;
    CREATE TABLE bookmarks (
        document TEXT NOT NULL,
        position INTEGER NOT NULL,
        page INTEGER NOT NULL,
        level INTEGER NOT NULL,
        title TEXT NOT NULL,
        PRIMARY KEY (document, position)
    ) STRICT;
    CREATE TABLE problems (
        key TEXT PRIMARY KEY,
        problem TEXT NOT NULL
    ) STRICT;
    CREATE VIRTUAL TABLE pages_fts USING fts5(
        body,
        section,
        content = 'pages',
        content_rowid = 'id',
        tokenize = 'unicode61 remove_diacritics 2'
    );
    CREATE TRIGGER pages_after_insert AFTER INSERT ON pages BEGIN
        INSERT INTO pages_fts (rowid, body, section) VALUES (new.id, new.body, new.section);
    END;
    CREATE TRIGGER pages_after_delete AFTER DELETE ON pages BEGIN
        INSERT INTO pages_fts (pages_fts, rowid, body, section)
        VALUES ('delete', old.id, old.body, old.section);
    END;
"#,
    r#"
    CREATE TABLE paragraphs (
        id INTEGER PRIMARY KEY,
        document TEXT NOT NULL,
        page INTEGER NOT NULL,
        position INTEGER NOT NULL,
        kind TEXT NOT NULL,
        continues INTEGER NOT NULL,
        body TEXT NOT NULL,
        -- The section heading and table caption the paragraph falls under, searched with it.
        context TEXT NOT NULL,
        -- The heading of the section the paragraph is in, or the paragraph itself if it is one.
        section TEXT,
        UNIQUE (document, position)
    ) STRICT;
    CREATE VIRTUAL TABLE paragraphs_fts USING fts5(
        body,
        context,
        content = 'paragraphs',
        content_rowid = 'id',
        tokenize = 'unicode61 remove_diacritics 2'
    );
    CREATE TRIGGER paragraphs_after_insert AFTER INSERT ON paragraphs BEGIN
        INSERT INTO paragraphs_fts (rowid, body, context) VALUES (new.id, new.body, new.context);
    END;
    CREATE TRIGGER paragraphs_after_delete AFTER DELETE ON paragraphs BEGIN
        INSERT INTO paragraphs_fts (paragraphs_fts, rowid, body, context)
        VALUES ('delete', old.id, old.body, old.context);
    END;
    -- Documents indexed before paragraphs existed are indexed again by the next update.
    UPDATE documents SET sha256 = '';
"#,
    r#"
    -- The embedding of each paragraph, for the search by meaning; it goes with its paragraph.
    CREATE TABLE vectors (
        paragraph INTEGER PRIMARY KEY,
        vector BLOB NOT NULL
    ) STRICT;
    CREATE TRIGGER paragraphs_delete_vector AFTER DELETE ON paragraphs BEGIN
        DELETE FROM vectors WHERE paragraph = old.id;
    END;
    -- The SHA-256 of the model the vectors come from: vectors of another model do not compare.
    CREATE TABLE vector_model (
        id INTEGER PRIMARY KEY CHECK (id = 0),
        sha256 TEXT NOT NULL
    ) STRICT;
"#,
];

/// Highlighted terms in [`SearchHit::snippet`] are wrapped in these characters.
pub const HIGHLIGHT_START: char = '\u{2}';
pub const HIGHLIGHT_END: char = '\u{3}';
const SNIPPET_TOKENS: i32 = 24;
/// The weight in `docs_extract` of the heading and caption a paragraph falls under, against 1
/// for its own text: they place a table row such as "Header Version 0 4" under its subject.
const CONTEXT_WEIGHT: f64 = 0.5;
/// Paragraphs embedded in one request to the embedding model.
const EMBED_BATCH: u32 = 128;
/// The word matches, and the paragraphs nearest in meaning, `docs_extract` asks the reranker
/// to order.
const RERANK_CANDIDATES: u32 = 60;
/// The most paragraphs of one table that `docs_extract` returns whole.
const MAX_TABLE_PARAGRAPHS: u32 = 80;

/// The searchable index of a library, stored in SQLite with FTS5.
pub struct Index {
    connection: Connection,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchQuery {
    pub text: String,
    pub vendor: Option<String>,
    pub set: Option<String>,
    pub document_kind: Option<String>,
    pub relevance: Option<String>,
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchHit {
    pub key: String,
    pub kind: SourceKind,
    pub title: String,
    pub revision: String,
    pub page: u32,
    pub section: Option<String>,
    pub snippet: String,
}

impl SearchHit {
    pub fn citation(&self) -> String {
        citation(
            self.kind,
            &self.key,
            &self.revision,
            self.section.as_deref(),
            self.page,
        )
    }
}

/// The models that help `docs_extract`, each one optional.
#[derive(Default)]
pub struct Helpers<'a> {
    pub reranker: Option<&'a mut dyn Rerank>,
    pub meaning: Option<Meaning<'a>>,
}

/// A question as a vector, with the vectors of the paragraphs to compare it with.
pub struct Meaning<'a> {
    pub vectors: &'a VectorSet,
    pub query: Vec<i8>,
}

/// The vectors of the paragraphs, held in memory for the search by meaning.
#[derive(Debug, Default)]
pub struct VectorSet {
    ids: Vec<i64>,
    data: Vec<i8>,
    key: VectorsKey,
}

/// What changes whenever vectors are added or removed: paragraphs indexed again get new ids.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct VectorsKey {
    count: usize,
    id_sum: f64,
}

impl VectorSet {
    pub fn key(&self) -> VectorsKey {
        self.key
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// The ids of the `count` paragraphs nearest to `query`, nearest first.
    pub fn nearest(&self, query: &[i8], count: usize) -> Vec<i64> {
        let mut scored: Vec<(i32, i64)> = self
            .data
            .chunks_exact(VECTOR_DIMENSIONS)
            .zip(&self.ids)
            .map(|(vector, id)| {
                let score = vector
                    .iter()
                    .zip(query)
                    .map(|(a, b)| i32::from(*a) * i32::from(*b))
                    .sum();
                (score, *id)
            })
            .collect();
        let count = count.min(scored.len());
        if count == 0 {
            return Vec::new();
        }
        scored.select_nth_unstable_by(count - 1, |a, b| b.0.cmp(&a.0));
        scored.truncate(count);
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        scored.into_iter().map(|(_, id)| id).collect()
    }
}

/// How many paragraphs have a vector of the current embedding model.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VectorProgress {
    pub done: usize,
    pub total: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Extraction {
    pub passages: Vec<Passage>,
    /// Why the reranker given to [`Index::extract`] could not order the paragraphs.
    pub rerank_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExtractQuery {
    pub text: String,
    pub vendor: Option<String>,
    /// The most paragraphs to match; their context comes on top.
    pub limit: usize,
}

/// Paragraphs of one page, or of one section of a Markdown document, in reading order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Passage {
    pub key: String,
    pub kind: SourceKind,
    pub title: String,
    pub revision: String,
    pub page: u32,
    pub section: Option<String>,
    /// The matched paragraphs and their context: the caption of the table of a matched
    /// paragraph, or the text it continues from or into on another page.
    pub paragraphs: Vec<String>,
}

impl Passage {
    pub fn citation(&self) -> String {
        citation(
            self.kind,
            &self.key,
            &self.revision,
            self.section.as_deref(),
            self.page,
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedDocument {
    pub key: String,
    pub kind: SourceKind,
    pub title: String,
    pub revision: String,
    pub pages: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IndexedPage {
    pub number: u32,
    pub section: Option<String>,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateProgress {
    pub done: usize,
    pub total: usize,
    pub current: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UpdateReport {
    pub indexed: usize,
    pub unchanged: usize,
    pub removed: usize,
    pub problems: usize,
    pub cancelled: bool,
}

/// The values present in the index for each search filter.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facets {
    pub vendors: Vec<String>,
    pub sets: Vec<String>,
    pub document_kinds: Vec<String>,
    pub relevances: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct IndexStatus {
    pub documents: usize,
    pub pages: usize,
    /// Documents that could not be indexed in the last update, with the reason.
    pub problems: Vec<(String, String)>,
}

impl Index {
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
            bail!("cannot open the documentation index {}", path.display());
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

    /// Brings the index in line with `library`: indexes new and changed documents and removes
    /// documents no longer in the library. Each document is committed on its own, so an
    /// interrupted update keeps the documents already indexed.
    pub fn update(
        &self,
        library: &Library,
        engine: Option<&PdfEngine>,
        cancelled: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(UpdateProgress),
    ) -> Result<UpdateReport> {
        let indexed = self.indexed_versions()?;
        let sources = library.sources();
        let mut report = UpdateReport::default();

        let keys: HashSet<&str> = sources.iter().map(|source| source.key.as_str()).collect();
        for key in indexed.keys().filter(|key| !keys.contains(key.as_str())) {
            self.connection
                .with_savepoint("remove_document", || self.remove_document(key))?;
            report.removed += 1;
        }
        let problem_keys = self
            .connection
            .select::<String>("SELECT key FROM problems")?()?;
        for key in problem_keys
            .iter()
            .filter(|key| !keys.contains(key.as_str()))
        {
            self.set_problem(key, None)?;
        }

        for (done, source) in sources.iter().enumerate() {
            if cancelled() {
                report.cancelled = true;
                break;
            }
            progress(UpdateProgress {
                done,
                total: sources.len(),
                current: source.key.clone(),
            });
            match self.update_source(source, indexed.get(&source.key), engine, cancelled)? {
                SourceOutcome::Indexed => report.indexed += 1,
                SourceOutcome::Unchanged => report.unchanged += 1,
                SourceOutcome::Problem => report.problems += 1,
                SourceOutcome::Cancelled => {
                    report.cancelled = true;
                    break;
                }
            }
        }
        Ok(report)
    }

    fn update_source(
        &self,
        source: &Source,
        indexed: Option<&IndexedVersion>,
        engine: Option<&PdfEngine>,
        cancelled: &dyn Fn() -> bool,
    ) -> Result<SourceOutcome> {
        let content = match source.kind {
            SourceKind::Pdf => match verify_file(source)? {
                Ok(sha256) => SourceContent::Pdf { sha256 },
                Err(problem) => {
                    // An index built from the catalog revision stays valid while the file is
                    // unavailable; one built from different content does not.
                    self.connection.with_savepoint("file_problem", || {
                        if matches!(problem, FileProblem::Sha256Mismatch { .. })
                            && indexed.is_some()
                        {
                            self.remove_document(&source.key)?;
                        }
                        self.set_problem(&source.key, Some(&problem.to_string()))
                    })?;
                    return Ok(SourceOutcome::Problem);
                }
            },
            SourceKind::Markdown => {
                let text = std::fs::read_to_string(&source.path)
                    .with_context(|| format!("reading {}", source.path.display()))?;
                SourceContent::Markdown {
                    sha256: sha256_hex(text.as_bytes()),
                    text,
                }
            }
        };

        let unchanged = indexed.is_some_and(|indexed| {
            indexed.sha256 == content.sha256() && indexed.revision == source.revision
        });
        if unchanged {
            self.set_problem(&source.key, None)?;
            return Ok(SourceOutcome::Unchanged);
        }

        let extracted = match content {
            SourceContent::Pdf { sha256 } => {
                let Some(engine) = engine else {
                    self.set_problem(&source.key, Some("PDFium is not available"))?;
                    return Ok(SourceOutcome::Problem);
                };
                let pdf = match engine.extract(&source.path, cancelled) {
                    Ok(Some(pdf)) => pdf,
                    Ok(None) => return Ok(SourceOutcome::Cancelled),
                    Err(error) => {
                        self.set_problem(&source.key, Some(&format!("{error:#}")))?;
                        return Ok(SourceOutcome::Problem);
                    }
                };
                let sections = page_sections(pdf.pages.len(), &pdf.bookmarks);
                let paragraphs = (1..)
                    .zip(document_paragraphs(&pdf.layouts))
                    .flat_map(|(page, paragraphs)| {
                        paragraphs
                            .into_iter()
                            .map(move |paragraph| (page, paragraph))
                    })
                    .collect();
                ExtractedDocument {
                    title: source.title.clone(),
                    sha256,
                    pages: pdf.pages.into_iter().zip(sections).collect(),
                    paragraphs,
                    bookmarks: pdf.bookmarks,
                }
            }
            SourceContent::Markdown { sha256, text } => {
                let document = markdown::parse(&text);
                let mut paragraphs = Vec::new();
                let mut pages = Vec::new();
                for (page, section) in (1..).zip(document.sections) {
                    let heading = section.heading.iter().map(|heading| Paragraph {
                        kind: ParagraphKind::Heading,
                        text: heading.clone(),
                        continues: false,
                    });
                    let blocks = section.blocks.into_iter().map(|text| Paragraph {
                        kind: ParagraphKind::Text,
                        text,
                        continues: false,
                    });
                    paragraphs.extend(heading.chain(blocks).map(|paragraph| (page, paragraph)));
                    pages.push((section.text, section.heading));
                }
                ExtractedDocument {
                    title: document.title.unwrap_or_else(|| source.title.clone()),
                    sha256,
                    pages,
                    paragraphs,
                    bookmarks: Vec::new(),
                }
            }
        };

        self.connection.with_savepoint("index_document", || {
            self.remove_document(&source.key)?;
            self.insert_document(source, &extracted)?;
            self.set_problem(&source.key, None)
        })?;
        Ok(SourceOutcome::Indexed)
    }

    fn insert_document(&self, source: &Source, document: &ExtractedDocument) -> Result<()> {
        let pages = u32::try_from(document.pages.len()).context("too many pages")?;
        self.connection.exec_bound::<(
            &str,
            &str,
            &str,
            &str,
            &str,
            Option<&str>,
            Option<&str>,
            Option<&str>,
            Option<&str>,
            u32,
        )>(
            "INSERT INTO documents (key, kind, title, revision, sha256, vendor, set_name, document_kind, relevance, pages)
             VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
        )?((
            &source.key,
            source.kind.as_str(),
            &document.title,
            &source.revision,
            &document.sha256,
            source.vendor.as_deref(),
            source.set.as_deref(),
            source.document_kind.as_deref(),
            source.relevance.as_deref(),
            pages,
        ))?;

        let mut insert_page = self
            .connection
            .exec_bound::<(&str, u32, Option<&str>, &str)>(
                "INSERT INTO pages (document, number, section, body) VALUES (?, ?, ?, ?)",
            )?;
        for (number, (text, section)) in (1..).zip(&document.pages) {
            insert_page((&source.key, number, section.as_deref(), text))?;
        }

        let mut insert_paragraph = self
            .connection
            .exec_bound::<(&str, u32, u32, &str, bool, &str, &str, Option<&str>)>(
                "INSERT INTO paragraphs (document, page, position, kind, continues, body, context, section)
                 VALUES (?, ?, ?, ?, ?, ?, ?, ?)",
            )?;
        let mut heading: Option<&str> = None;
        let mut caption: Option<&str> = None;
        for (position, (page, paragraph)) in (0..).zip(&document.paragraphs) {
            let context = match paragraph.kind {
                ParagraphKind::Heading => {
                    heading = Some(&paragraph.text);
                    caption = None;
                    String::new()
                }
                ParagraphKind::Caption => heading.unwrap_or_default().to_string(),
                ParagraphKind::Text => [heading, caption]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join("\n"),
            };
            insert_paragraph((
                &source.key,
                *page,
                position,
                paragraph.kind.as_str(),
                paragraph.continues,
                &paragraph.text,
                &context,
                heading,
            ))?;
            if paragraph.kind == ParagraphKind::Caption {
                caption = Some(&paragraph.text);
            }
        }

        let mut insert_bookmark = self.connection.exec_bound::<(&str, u32, u32, u16, &str)>(
            "INSERT INTO bookmarks (document, position, page, level, title) VALUES (?, ?, ?, ?, ?)",
        )?;
        for (position, bookmark) in (0..).zip(&document.bookmarks) {
            insert_bookmark((
                &source.key,
                position,
                bookmark.page,
                bookmark.level,
                &bookmark.title,
            ))?;
        }
        Ok(())
    }

    fn remove_document(&self, key: &str) -> Result<()> {
        for statement in [
            "DELETE FROM pages WHERE document = ?",
            "DELETE FROM paragraphs WHERE document = ?",
            "DELETE FROM bookmarks WHERE document = ?",
            "DELETE FROM documents WHERE key = ?",
            "DELETE FROM problems WHERE key = ?",
        ] {
            self.connection.exec_bound::<&str>(statement)?(key)?;
        }
        Ok(())
    }

    fn set_problem(&self, key: &str, problem: Option<&str>) -> Result<()> {
        match problem {
            Some(problem) => self.connection.exec_bound::<(&str, &str)>(
                "INSERT INTO problems (key, problem) VALUES (?, ?)
                 ON CONFLICT (key) DO UPDATE SET problem = excluded.problem",
            )?((key, problem)),
            None => self
                .connection
                .exec_bound::<&str>("DELETE FROM problems WHERE key = ?")?(key),
        }
    }

    fn indexed_versions(&self) -> Result<HashMap<String, IndexedVersion>> {
        let rows = self
            .connection
            .select::<(String, String, String)>("SELECT key, sha256, revision FROM documents")?(
        )?;
        Ok(rows
            .into_iter()
            .map(|(key, sha256, revision)| (key, IndexedVersion { sha256, revision }))
            .collect())
    }

    pub fn status(&self) -> Result<IndexStatus> {
        let documents = self
            .connection
            .select_row::<usize>("SELECT count(*) FROM documents")?()?
        .unwrap_or(0);
        let pages = self
            .connection
            .select_row::<usize>("SELECT count(*) FROM pages")?()?
        .unwrap_or(0);
        let problems = self
            .connection
            .select::<(String, String)>("SELECT key, problem FROM problems ORDER BY key")?(
        )?;
        Ok(IndexStatus {
            documents,
            pages,
            problems,
        })
    }

    pub fn facets(&self) -> Result<Facets> {
        let values = |column: &str| -> Result<Vec<String>> {
            self.connection.select::<String>(&format!(
                "SELECT DISTINCT {column} FROM documents WHERE {column} IS NOT NULL ORDER BY {column}"
            ))?()
        };
        Ok(Facets {
            vendors: values("vendor")?,
            sets: values("set_name")?,
            document_kinds: values("document_kind")?,
            relevances: values("relevance")?,
        })
    }

    pub fn search(&self, query: &SearchQuery) -> Result<Vec<SearchHit>> {
        let Some(fts_query) = fts_query(&query.text) else {
            return Ok(Vec::new());
        };
        let limit = u32::try_from(query.limit).unwrap_or(u32::MAX);
        let rows = self.connection.select_bound::<(
            &str,
            Option<&str>,
            Option<&str>,
            Option<&str>,
            Option<&str>,
            u32,
        ), (String, String, String, String, u32, Option<String>, String)>(
            &format!(
                "SELECT d.key, d.kind, d.title, d.revision, p.number, p.section,
                    snippet(pages_fts, 0, char({start}), char({end}), '…', {SNIPPET_TOKENS})
             FROM pages_fts
             JOIN pages p ON p.id = pages_fts.rowid
             JOIN documents d ON d.key = p.document
             WHERE pages_fts MATCH ?1
               AND (?2 IS NULL OR d.vendor = ?2)
               AND (?3 IS NULL OR d.set_name = ?3)
               AND (?4 IS NULL OR d.document_kind = ?4)
               AND (?5 IS NULL OR d.relevance = ?5)
             ORDER BY bm25(pages_fts)
             LIMIT ?6",
                start = HIGHLIGHT_START as u32,
                end = HIGHLIGHT_END as u32,
            ),
        )?((
            &fts_query,
            query.vendor.as_deref(),
            query.set.as_deref(),
            query.document_kind.as_deref(),
            query.relevance.as_deref(),
            limit,
        ))?;
        rows.into_iter()
            .map(|(key, kind, title, revision, page, section, snippet)| {
                Ok(SearchHit {
                    kind: parse_kind(&kind)?,
                    key,
                    title,
                    revision,
                    page,
                    section,
                    snippet,
                })
            })
            .collect()
    }

    /// The paragraphs that best answer `query`, with the caption of their table and the text
    /// they continue from or into on the next page. Passages are grouped by document, best
    /// match first, and follow the page order within each document.
    ///
    /// The candidates are the best word matches and, with `helpers.meaning`, the paragraphs
    /// nearest in meaning, each [`RERANK_CANDIDATES`] at most. A reranker orders them, reading
    /// each with the heading and caption it falls under; without one, or if it fails, the two
    /// rankings are merged and [`Extraction::rerank_error`] says why.
    pub fn extract(&self, query: &ExtractQuery, helpers: Helpers<'_>) -> Result<Extraction> {
        let Helpers { reranker, meaning } = helpers;
        let limit = u32::try_from(query.limit).unwrap_or(u32::MAX);
        let candidates = if reranker.is_some() || meaning.is_some() {
            limit.max(RERANK_CANDIDATES)
        } else {
            limit
        };
        let mut words: Vec<Candidate> = Vec::new();
        if let Some(fts_query) = fts_any_query(&query.text) {
            let rows = self.connection.select_bound::<(&str, Option<&str>, u32), CandidateRow>(&format!(
                "SELECT p.id, p.document, p.position, p.page, p.kind, p.continues, p.body, p.section, p.context
                 FROM paragraphs_fts
                 JOIN paragraphs p ON p.id = paragraphs_fts.rowid
                 JOIN documents d ON d.key = p.document
                 WHERE paragraphs_fts MATCH ?1 AND (?2 IS NULL OR d.vendor = ?2)
                 ORDER BY bm25(paragraphs_fts, 1.0, {CONTEXT_WEIGHT})
                 LIMIT ?3"
            ))?((&fts_query, query.vendor.as_deref(), candidates))?;
            words = rows.into_iter().map(Candidate::from).collect();
        }
        let mut nearest: Vec<Candidate> = Vec::new();
        if let Some(meaning) = &meaning {
            let mut row = self.connection.select_row_bound::<(i64, Option<&str>), CandidateRow>(
                "SELECT p.id, p.document, p.position, p.page, p.kind, p.continues, p.body, p.section, p.context
                 FROM paragraphs p JOIN documents d ON d.key = p.document
                 WHERE p.id = ?1 AND (?2 IS NULL OR d.vendor = ?2)",
            )?;
            // A vendor filter drops some of the nearest paragraphs, so a few more are scored.
            let wanted = usize::try_from(candidates).unwrap_or(usize::MAX);
            for id in meaning
                .vectors
                .nearest(&meaning.query, wanted.saturating_mul(4))
            {
                if nearest.len() == wanted {
                    break;
                }
                if let Some(found) = row((id, query.vendor.as_deref()))? {
                    nearest.push(Candidate::from(found));
                }
            }
        }

        let limit = usize::try_from(limit).unwrap_or(usize::MAX);
        let candidates = merge_rankings(&words, &nearest);
        let mut rerank_error = None;
        let ranked: Vec<Candidate> = match reranker {
            Some(reranker) if !candidates.is_empty() => {
                let documents: Vec<String> = candidates
                    .iter()
                    .map(|candidate| paragraph_text(&candidate.context, &candidate.paragraph.5))
                    .collect();
                match reranker.scores(&query.text, &documents) {
                    Ok(scores) => {
                        let mut scored: Vec<_> = candidates.into_iter().zip(scores).collect();
                        // Stable: equal scores keep the merged order.
                        scored.sort_by(|(_, a), (_, b)| b.total_cmp(a));
                        scored.into_iter().map(|(candidate, _)| candidate).collect()
                    }
                    Err(error) => {
                        rerank_error = Some(format!("{error:#}"));
                        candidates
                    }
                }
            }
            _ => candidates,
        };
        let hits: Vec<StoredParagraph> = ranked
            .into_iter()
            .take(limit)
            .map(|candidate| candidate.paragraph)
            .collect();

        let mut order: Vec<String> = Vec::new();
        let mut chosen: HashMap<String, BTreeMap<u32, StoredParagraph>> = HashMap::new();
        // Matches in each table, by its caption: a matched caption counts as two.
        let mut tables: BTreeMap<(String, u32), (StoredParagraph, usize)> = BTreeMap::new();
        for hit in hits {
            let document = hit.0.clone();
            if !chosen.contains_key(&document) {
                order.push(document.clone());
            }
            let (caption, weight) = if hit.3 == ParagraphKind::Caption.as_str() {
                (Some(hit.clone()), 2)
            } else {
                (self.table_caption(&hit)?, 1)
            };
            let paragraphs = chosen.entry(document).or_default();
            if let Some(caption) = caption {
                let key = (caption.0.clone(), caption.1);
                paragraphs.insert(caption.1, caption.clone());
                tables.entry(key).or_insert((caption, 0)).1 += weight;
            }
            for continued in self.continued_text(&hit)? {
                paragraphs.insert(continued.1, continued);
            }
            paragraphs.insert(hit.1, hit);
        }
        for (caption, matches) in tables.into_values() {
            if matches >= 2 {
                let paragraphs = chosen.entry(caption.0.clone()).or_default();
                for row in self.table(&caption)? {
                    paragraphs.insert(row.1, row);
                }
            }
        }

        let mut passages = Vec::new();
        for key in order {
            let Some(document) = self.document(&key)? else {
                continue;
            };
            let mut current: Option<Passage> = None;
            for (_, _, page, _, _, text, section) in
                chosen.remove(&key).unwrap_or_default().into_values()
            {
                // Paragraphs under a detected heading cite it; others cite the page's section.
                let section = match section {
                    Some(section) => Some(section),
                    None => self.page(&key, page)?.and_then(|page| page.section),
                };
                if current
                    .as_ref()
                    .is_some_and(|passage| passage.page != page || passage.section != section)
                {
                    passages.extend(current.take());
                }
                let passage = match &mut current {
                    Some(passage) => passage,
                    None => current.insert(Passage {
                        key: document.key.clone(),
                        kind: document.kind,
                        title: document.title.clone(),
                        revision: document.revision.clone(),
                        page,
                        section,
                        paragraphs: Vec::new(),
                    }),
                };
                passage.paragraphs.push(text);
            }
            passages.extend(current);
        }
        Ok(Extraction {
            passages,
            rerank_error,
        })
    }

    /// The caption of the table a text paragraph belongs to: the last heading or caption
    /// before it, if that is a caption on its page or the one before.
    fn table_caption(&self, paragraph: &StoredParagraph) -> Result<Option<StoredParagraph>> {
        let (document, position, page, kind, _, _, _) = paragraph;
        if kind != ParagraphKind::Text.as_str() {
            return Ok(None);
        }
        let caption = self
            .connection
            .select_row_bound::<(&str, u32), StoredParagraph>(
                "SELECT document, position, page, kind, continues, body, section FROM paragraphs
                 WHERE document = ? AND position < ? AND kind IN ('heading', 'caption')
                 ORDER BY position DESC LIMIT 1",
            )?((document, *position))?;
        Ok(caption.filter(|caption| {
            caption.3 == ParagraphKind::Caption.as_str() && caption.2 + 1 >= *page
        }))
    }

    /// The paragraphs a paragraph continues from or into across a page break.
    fn continued_text(&self, paragraph: &StoredParagraph) -> Result<Vec<StoredParagraph>> {
        let (document, position, page, _, continues, _, _) = paragraph;
        let at = |position: u32| {
            self.connection
                .select_row_bound::<(&str, u32), StoredParagraph>(
                "SELECT document, position, page, kind, continues, body, section FROM paragraphs
                     WHERE document = ? AND position = ?",
            )?((document, position))
        };
        let mut continued = Vec::new();
        if let Some(before) = position.checked_sub(1) {
            continued.extend(at(before)?.filter(|before| before.4 && before.2 + 1 == *page));
        }
        if *continues {
            continued.extend(at(position + 1)?.filter(|after| after.2 == page + 1));
        }
        Ok(continued)
    }

    /// The paragraphs of the table that `caption` opens, through the captions of its
    /// continuations on the next pages ("Table 12-7. … (Contd.)"), up to the next heading or
    /// other table.
    fn table(&self, caption: &StoredParagraph) -> Result<Vec<StoredParagraph>> {
        let label = caption_label(&caption.5);
        let following = self
            .connection
            .select_bound::<(&str, u32, u32), StoredParagraph>(
                "SELECT document, position, page, kind, continues, body, section FROM paragraphs
                 WHERE document = ? AND position > ? ORDER BY position LIMIT ?",
            )?((&caption.0, caption.1, MAX_TABLE_PARAGRAPHS))?;
        Ok(following
            .into_iter()
            .take_while(|paragraph| {
                paragraph.3 == ParagraphKind::Text.as_str()
                    || (paragraph.3 == ParagraphKind::Caption.as_str()
                        && caption_label(&paragraph.5) == label)
            })
            .collect())
    }

    /// How many paragraphs have a vector of the embedding model with SHA-256 `model`.
    pub fn vector_progress(&self, model: &str) -> Result<VectorProgress> {
        let total = self
            .connection
            .select_row::<usize>("SELECT count(*) FROM paragraphs")?()?
        .unwrap_or(0);
        let done = if self.vector_model()?.as_deref() == Some(model) {
            self.connection
                .select_row::<usize>("SELECT count(*) FROM vectors")?()?
            .unwrap_or(0)
        } else {
            0
        };
        Ok(VectorProgress { done, total })
    }

    fn vector_model(&self) -> Result<Option<String>> {
        self.connection
            .select_row::<String>("SELECT sha256 FROM vector_model WHERE id = 0")?()
    }

    /// Gives a vector of the embedding model with SHA-256 `model` to every paragraph that has
    /// none, [`EMBED_BATCH`] paragraphs at a time; vectors of another model are removed first.
    /// Each batch is committed on its own, so an interrupted run resumes where it stopped.
    /// Returns false if cancelled.
    pub fn embed_paragraphs(
        &self,
        model: &str,
        embed: &mut dyn FnMut(&[String]) -> Result<Vec<Vec<i8>>>,
        cancelled: &dyn Fn() -> bool,
        progress: &mut dyn FnMut(VectorProgress),
    ) -> Result<bool> {
        if self.vector_model()?.as_deref() != Some(model) {
            self.connection.with_savepoint("vector_model", || {
                self.connection.exec("DELETE FROM vectors")?()?;
                self.connection.exec_bound::<&str>(
                    "INSERT INTO vector_model (id, sha256) VALUES (0, ?)
                     ON CONFLICT (id) DO UPDATE SET sha256 = excluded.sha256",
                )?(model)
            })?;
        }
        let mut status = self.vector_progress(model)?;
        progress(status);
        let mut after = 0;
        loop {
            if cancelled() {
                return Ok(false);
            }
            let batch = self
                .connection
                .select_bound::<(i64, u32), (i64, String, String)>(
                    "SELECT p.id, p.context, p.body FROM paragraphs p
                     WHERE p.id > ?1 AND NOT EXISTS (SELECT 1 FROM vectors v WHERE v.paragraph = p.id)
                     ORDER BY p.id LIMIT ?2",
                )?((after, EMBED_BATCH))?;
            let Some((last, _, _)) = batch.last() else {
                return Ok(true);
            };
            after = *last;
            let texts: Vec<String> = batch
                .iter()
                .map(|(_, context, body)| paragraph_text(context, body))
                .collect();
            let vectors = embed(&texts)?;
            if vectors.len() != batch.len()
                || vectors
                    .iter()
                    .any(|vector| vector.len() != VECTOR_DIMENSIONS)
            {
                bail!("the embedding model returned vectors of the wrong number or size");
            }
            self.connection.with_savepoint("vectors", || {
                let mut insert = self.connection.exec_bound::<(i64, Vec<u8>)>(
                    "INSERT INTO vectors (paragraph, vector) VALUES (?, ?)",
                )?;
                for ((id, _, _), vector) in batch.iter().zip(&vectors) {
                    // Stored as the bytes of the signed values.
                    insert((*id, vector.iter().map(|value| *value as u8).collect()))?;
                }
                Ok(())
            })?;
            status.done += batch.len();
            progress(status);
        }
    }

    /// The vectors of the embedding model with SHA-256 `model`, or `None` when they are the
    /// ones `known` describes, so that an unchanged set is not read again.
    pub fn load_vectors(
        &self,
        model: &str,
        known: Option<VectorsKey>,
    ) -> Result<Option<VectorSet>> {
        if self.vector_model()?.as_deref() != Some(model) {
            return Ok(Some(VectorSet::default()));
        }
        let (count, id_sum) = self
            .connection
            .select_row::<(usize, f64)>("SELECT count(*), total(paragraph) FROM vectors")?(
        )?
        .unwrap_or_default();
        let key = VectorsKey { count, id_sum };
        if known == Some(key) {
            return Ok(None);
        }
        let rows = self.connection.select::<(i64, Vec<u8>)>(
            "SELECT paragraph, vector FROM vectors ORDER BY paragraph",
        )?()?;
        let mut set = VectorSet {
            ids: Vec::with_capacity(rows.len()),
            data: Vec::with_capacity(rows.len() * VECTOR_DIMENSIONS),
            key,
        };
        for (id, vector) in rows {
            if vector.len() != VECTOR_DIMENSIONS {
                bail!("the vector of paragraph {id} has {} bytes", vector.len());
            }
            set.ids.push(id);
            set.data.extend(vector.into_iter().map(|byte| byte as i8));
        }
        Ok(Some(set))
    }

    pub fn document(&self, key: &str) -> Result<Option<IndexedDocument>> {
        let row = self
            .connection
            .select_row_bound::<&str, (String, String, String, String, u32)>(
                "SELECT key, kind, title, revision, pages FROM documents WHERE key = ?",
            )?(key)?;
        row.map(|(key, kind, title, revision, pages)| {
            Ok(IndexedDocument {
                kind: parse_kind(&kind)?,
                key,
                title,
                revision,
                pages,
            })
        })
        .transpose()
    }

    pub fn page(&self, key: &str, number: u32) -> Result<Option<IndexedPage>> {
        let row = self
            .connection
            .select_row_bound::<(&str, u32), (Option<String>, String)>(
                "SELECT section, body FROM pages WHERE document = ? AND number = ?",
            )?((key, number))?;
        Ok(row.map(|(section, text)| IndexedPage {
            number,
            section,
            text,
        }))
    }

    pub fn bookmarks(&self, key: &str) -> Result<Vec<Bookmark>> {
        let rows = self.connection.select_bound::<&str, (String, u32, u16)>(
            "SELECT title, page, level FROM bookmarks WHERE document = ? ORDER BY position",
        )?(key)?;
        Ok(rows
            .into_iter()
            .map(|(title, page, level)| Bookmark { title, page, level })
            .collect())
    }
}

/// The text a model reads for a paragraph: the heading and caption it falls under, then the
/// paragraph.
pub fn paragraph_text(context: &str, body: &str) -> String {
    if context.is_empty() {
        body.to_string()
    } else {
        format!("{context}\n{body}")
    }
}

/// Id, document, position, page, kind, continues, text, section and context of a paragraph.
type CandidateRow = (
    i64,
    String,
    u32,
    u32,
    String,
    bool,
    String,
    Option<String>,
    String,
);

/// A paragraph that may answer a question.
struct Candidate {
    id: i64,
    paragraph: StoredParagraph,
    context: String,
}

impl From<CandidateRow> for Candidate {
    fn from(row: CandidateRow) -> Self {
        let (id, document, position, page, kind, continues, body, section, context) = row;
        Self {
            id,
            paragraph: (document, position, page, kind, continues, body, section),
            context,
        }
    }
}

/// The candidates of both rankings, by reciprocal rank fusion: each paragraph scores
/// 1 / (60 + rank) in each ranking it is in, so one ranked high in both comes first.
fn merge_rankings(words: &[Candidate], nearest: &[Candidate]) -> Vec<Candidate> {
    const OFFSET: f64 = 60.;
    let mut scores: Vec<(i64, f64)> = Vec::new();
    let mut add = |id: i64, rank: usize| {
        // Precision is irrelevant: ranks are small.
        let score = 1. / (OFFSET + rank as f64);
        match scores.iter_mut().find(|(seen, _)| *seen == id) {
            Some((_, total)) => *total += score,
            None => scores.push((id, score)),
        }
    };
    for (rank, candidate) in words.iter().enumerate() {
        add(candidate.id, rank);
    }
    for (rank, candidate) in nearest.iter().enumerate() {
        add(candidate.id, rank);
    }
    // Stable: equal scores keep the word matches first.
    scores.sort_by(|(_, a), (_, b)| b.total_cmp(a));
    scores
        .into_iter()
        .filter_map(|(id, _)| {
            words
                .iter()
                .chain(nearest)
                .find(|candidate| candidate.id == id)
                .map(|candidate| Candidate {
                    id,
                    paragraph: candidate.paragraph.clone(),
                    context: candidate.context.clone(),
                })
        })
        .collect()
}

/// "Table 12-7." in "Table 12-7. Microcode Update Field Definitions (Contd.)".
fn caption_label(caption: &str) -> Vec<&str> {
    caption.split_whitespace().take(2).collect()
}

/// Document, position, page, kind, continues, text and section of a stored paragraph.
type StoredParagraph = (String, u32, u32, String, bool, String, Option<String>);

struct IndexedVersion {
    sha256: String,
    revision: String,
}

enum SourceContent {
    Pdf { sha256: String },
    Markdown { sha256: String, text: String },
}

impl SourceContent {
    fn sha256(&self) -> &str {
        match self {
            SourceContent::Pdf { sha256 } | SourceContent::Markdown { sha256, .. } => sha256,
        }
    }
}

struct ExtractedDocument {
    title: String,
    sha256: String,
    /// Text and section heading of each page, or of each Markdown section.
    pages: Vec<(String, Option<String>)>,
    /// Each paragraph with its page, or the number of its Markdown section.
    paragraphs: Vec<(u32, Paragraph)>,
    bookmarks: Vec<Bookmark>,
}

enum SourceOutcome {
    Indexed,
    Unchanged,
    Problem,
    Cancelled,
}

fn parse_kind(kind: &str) -> Result<SourceKind> {
    match kind {
        "pdf" => Ok(SourceKind::Pdf),
        "markdown" => Ok(SourceKind::Markdown),
        other => bail!("unknown document kind {other:?} in the index"),
    }
}

/// The section of each page: the last bookmark, in outline order, that starts on or before it.
fn page_sections(page_count: usize, bookmarks: &[Bookmark]) -> Vec<Option<String>> {
    let mut starts: Vec<(u32, usize)> = bookmarks
        .iter()
        .enumerate()
        .map(|(position, bookmark)| (bookmark.page, position))
        .collect();
    starts.sort_unstable();
    let mut starts = starts.into_iter().peekable();
    let mut current = None;
    (1..=page_count)
        .map(|page| {
            while let Some(&(start, position)) = starts.peek() {
                if start as usize > page {
                    break;
                }
                current = bookmarks
                    .get(position)
                    .map(|bookmark| bookmark.title.clone());
                starts.next();
            }
            current.clone()
        })
        .collect()
}

/// Converts what the user types into an FTS5 query: words, "quoted phrases" and `prefix*`
/// terms, all required. FTS5 operators typed by the user are matched as plain text.
pub fn fts_query(input: &str) -> Option<String> {
    let terms = fts_terms(input);
    (!terms.is_empty()).then(|| {
        terms
            .into_iter()
            .map(|(term, _)| term)
            .collect::<Vec<_>>()
            .join(" ")
    })
}

/// Words that say nothing about the subject of a question, in English and Italian.
const STOP_WORDS: &[&str] = &[
    "a", "an", "and", "are", "as", "at", "be", "by", "can", "do", "does", "for", "from", "how",
    "in", "is", "it", "of", "on", "or", "that", "the", "this", "to", "what", "when", "which",
    "with", "che", "come", "con", "cosa", "da", "del", "della", "dei", "di", "e", "il", "in", "la",
    "le", "lo", "per", "quali", "quale", "si", "su", "un", "una",
];

/// Like [`fts_query`], but any term may match and plain words that say nothing about the
/// subject are left out: for questions, ranked by how well paragraphs match.
fn fts_any_query(input: &str) -> Option<String> {
    let terms: Vec<String> = fts_terms(input)
        .into_iter()
        .filter(|(_, word)| {
            word.as_deref()
                .is_none_or(|word| !STOP_WORDS.contains(&word.to_lowercase().as_str()))
        })
        .map(|(term, _)| term)
        .collect();
    (!terms.is_empty()).then(|| terms.join(" OR "))
}

/// The FTS5 terms of `input`, each with the plain word it came from (none for phrases and
/// prefixes).
fn fts_terms(input: &str) -> Vec<(String, Option<String>)> {
    let mut terms = Vec::new();
    let mut rest = input;
    while let Some(start) = rest.find(|character: char| !character.is_whitespace()) {
        rest = &rest[start..];
        let (term, prefix, remaining) = if let Some(after_quote) = rest.strip_prefix('"') {
            match after_quote.find('"') {
                Some(end) => (&after_quote[..end], false, &after_quote[end + 1..]),
                None => (after_quote, false, ""),
            }
        } else {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            let word = &rest[..end];
            match word.strip_suffix('*') {
                Some(stem) => (stem, true, &rest[end..]),
                None => (word, false, &rest[end..]),
            }
        };
        rest = remaining;
        let term = term.trim();
        if term.is_empty() {
            continue;
        }
        let quoted = format!("\"{}\"", term.replace('"', "\"\""));
        let plain_word = (!prefix && !term.contains(char::is_whitespace)).then(|| term.to_string());
        terms.push(if prefix {
            (format!("{quoted}*"), None)
        } else {
            (quoted, plain_word)
        });
    }
    terms
}

/// The number at the start of a section title: `12.11.1` in "12.11.1 Microcode Update",
/// `A.1` in "A.1 GUIDs". A title without such a number has none.
pub(crate) fn section_number(title: &str) -> Option<&str> {
    let (number, rest) = title.split_once(char::is_whitespace)?;
    if rest.trim().is_empty() {
        return None;
    }
    let mut parts = number.split('.');
    let first = parts.next()?;
    let first_is_letter = first.len() == 1
        && first
            .chars()
            .all(|character| character.is_ascii_uppercase());
    let first_is_number =
        !first.is_empty() && first.chars().all(|character| character.is_ascii_digit());
    let rest_are_numbers = parts
        .clone()
        .all(|part| !part.is_empty() && part.chars().all(|character| character.is_ascii_digit()));
    let has_more_parts = parts.next().is_some();
    ((first_is_number || (first_is_letter && has_more_parts)) && rest_are_numbers).then_some(number)
}

/// A citation in the format of Torven's GOVERNANCE, for example
/// `` `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400) ``.
pub fn citation(
    kind: SourceKind,
    key: &str,
    revision: &str,
    section: Option<&str>,
    page: u32,
) -> String {
    match kind {
        SourceKind::Pdf => match section.and_then(section_number) {
            Some(number) => format!("`{key}` rev. {revision} §{number} (p. {page})"),
            None => format!("`{key}` rev. {revision} (p. {page})"),
        },
        SourceKind::Markdown => match section {
            Some(section) => format!("`{key}` §{section} (torven {revision})"),
            None => format!("`{key}` (torven {revision})"),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn user_input_becomes_a_safe_fts_query() {
        assert_eq!(
            fts_query("microcode update").as_deref(),
            Some(r#""microcode" "update""#)
        );
        assert_eq!(
            fts_query(r#""signature table" micro* NEAR(x)"#).as_deref(),
            Some(r#""signature table" "micro"* "NEAR(x)""#)
        );
        assert_eq!(fts_query(r#"say "hi"#).as_deref(), Some(r#""say" "hi""#));
        assert_eq!(fts_query(r#"a"b"#).as_deref(), Some(r#""a""b""#));
        assert_eq!(fts_query("   * \"\" "), None);
    }

    #[test]
    fn citations_follow_the_governance_format() {
        assert_eq!(
            citation(
                SourceKind::Pdf,
                "intel-sdm-vol3a",
                "093",
                Some("12.11.1 Microcode Update"),
                400
            ),
            "`intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400)"
        );
        assert_eq!(
            citation(SourceKind::Pdf, "uefi", "2.11", Some("A.1 GUIDs"), 10),
            "`uefi` rev. 2.11 §A.1 (p. 10)"
        );
        assert_eq!(
            citation(SourceKind::Pdf, "uefi", "2.11", Some("Preface"), 3),
            "`uefi` rev. 2.11 (p. 3)"
        );
        assert_eq!(
            citation(
                SourceKind::Markdown,
                "docs/adr/ADR-9101.md",
                "b751f91",
                Some("Decisione"),
                2
            ),
            "`docs/adr/ADR-9101.md` §Decisione (torven b751f91)"
        );
    }

    #[test]
    fn section_numbers_are_recognised() {
        assert_eq!(section_number("12.11.1 Microcode Update"), Some("12.11.1"));
        assert_eq!(section_number("3 Overview"), Some("3"));
        assert_eq!(section_number("A.1 GUIDs"), Some("A.1"));
        assert_eq!(section_number("A Note"), None);
        assert_eq!(section_number("Preface"), None);
        assert_eq!(section_number("12.11.1"), None);
        assert_eq!(section_number("12..1 Broken"), None);
        assert_eq!(section_number("2026 Release Notes"), Some("2026"));
    }

    #[test]
    fn pages_take_the_last_bookmark_that_starts_before_them() {
        let bookmark = |title: &str, page, level| Bookmark {
            title: title.into(),
            page,
            level,
        };
        let bookmarks = [
            bookmark("1 Introduction", 1, 1),
            bookmark("12 Processor Management", 2, 1),
            bookmark("12.11.1 Microcode Update", 2, 2),
            bookmark("Index", 9, 1),
        ];
        assert_eq!(
            page_sections(3, &bookmarks),
            vec![
                Some("1 Introduction".into()),
                Some("12.11.1 Microcode Update".into()),
                Some("12.11.1 Microcode Update".into()),
            ]
        );
        assert_eq!(page_sections(2, &[]), vec![None, None]);
    }
}
