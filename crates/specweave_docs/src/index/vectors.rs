//! The vectors of the paragraphs for the search by meaning: computed with the local
//! embedding model, stored in the index and held in memory to find the nearest.

use super::*;

/// Paragraphs embedded in one request to the embedding model.
const EMBED_BATCH: u32 = 128;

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

impl Index {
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

    fn vector_model(&self) -> Result<Option<String>> {
        self.connection
            .select_row::<String>("SELECT sha256 FROM vector_model WHERE id = 0")?()
    }
}
