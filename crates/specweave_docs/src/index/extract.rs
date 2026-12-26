//! `docs_extract`: candidates by words and by meaning, the order the reranker or the fusion
//! of the two rankings gives them, and the context each paragraph comes with.

use super::*;

/// The weight in `docs_extract` of the heading and caption a paragraph falls under, against 1
/// for its own text: they place a table row such as "Header Version 0 4" under its subject.
const CONTEXT_WEIGHT: f64 = 0.5;

/// The word matches, and the paragraphs nearest in meaning, `docs_extract` asks the reranker
/// to order.
const RERANK_CANDIDATES: u32 = 60;

/// The most paragraphs of one table that `docs_extract` returns whole.
const MAX_TABLE_PARAGRAPHS: u32 = 80;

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

/// The text a model reads for a paragraph: the heading and caption it falls under, then the
/// paragraph.
pub fn paragraph_text(context: &str, body: &str) -> String {
    if context.is_empty() {
        body.to_string()
    } else {
        format!("{context}\n{body}")
    }
}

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

impl Index {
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
}
