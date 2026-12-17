use crate::{ContextNamespace, ContextPackOptions, StudioApplication};
use std::collections::{BTreeMap, HashSet};
use studio_ai::{
    AiError, BuiltContext, DisclosureAuthorization, EmbeddingProvider, EmbeddingRecord,
    GenerationProvider, LexicalCandidate, Namespace, ProviderCapabilities, ProviderClient,
    SourceReference, SqliteVectorStore, ValidatedCitation, VectorFilters, build_context,
    build_rag_user_prompt, content_sha256, hybrid_rank, rag_system_prompt,
    sanitize_unverified_citations, validate_citations,
};
use studio_core::CancellationToken;

#[derive(Debug, Clone)]
pub struct SemanticIndexOptions {
    pub embedding_model: String,
    pub embedding_model_version: String,
    pub strategy_version: u32,
    pub batch_size: usize,
    pub library_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SemanticIndexProgress {
    pub completed: u64,
    pub total: u64,
    pub indexed: u64,
    pub reused: u64,
    pub current_label: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SemanticIndexReport {
    pub total: u64,
    pub indexed: u64,
    pub reused: u64,
    pub cancelled: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SemanticIndexStatus {
    pub current_chunks: u64,
    pub valid_embeddings: u64,
    pub missing_or_obsolete_embeddings: u64,
    pub stale_revision_embeddings: u64,
    pub vector_store_bytes: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchMode {
    Documentation,
    Code,
    DocumentationAndCode,
}

#[derive(Debug, Clone, Default)]
pub struct HybridSearchOptions {
    pub mode: Option<SearchMode>,
    pub workspace_id: Option<String>,
    pub producer: Option<String>,
    pub architecture: Option<String>,
    pub revision: Option<String>,
    pub technology: Option<String>,
    pub source_refs: Option<HashSet<String>>,
    pub max_results: usize,
    pub max_context_tokens: usize,
    pub reserved_output_tokens: usize,
    pub additional_prompt_tokens: usize,
    pub embedding_model_version: String,
    pub strategy_version: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HybridSearchResult {
    pub context: BuiltContext,
    pub lexical_results: usize,
    pub semantic_results: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedAnswer {
    pub text: String,
    pub citations: Vec<ValidatedCitation>,
    pub unknown_citation_ids: Vec<String>,
    pub provider_id: String,
    pub model_id: String,
}

impl StudioApplication {
    pub fn ai_test_connection(provider: &ProviderClient) -> Result<ProviderCapabilities, AiError> {
        provider.test_connection()
    }

    pub fn semantic_index_status(
        &self,
        vector_store: &SqliteVectorStore,
        model: &str,
        model_version: &str,
        strategy_version: u32,
        library_id: Option<&str>,
    ) -> Result<SemanticIndexStatus, AiError> {
        let store = self
            .store()
            .map_err(|error| AiError::Storage(error.to_string()))?;
        let current_chunks = store
            .count_embedding_chunks(library_id)
            .map_err(|error| AiError::Storage(error.to_string()))?;
        let mut current = std::collections::HashMap::new();
        let mut valid = 0u64;
        let mut offset = 0u64;
        loop {
            let batch = store
                .list_embedding_chunks(500, offset, library_id)
                .map_err(|error| AiError::Storage(error.to_string()))?;
            if batch.is_empty() {
                break;
            }
            offset += batch.len() as u64;
            for chunk in batch {
                let digest = content_sha256(&chunk.text);
                current.insert(chunk.stable_label.clone(), digest.clone());
                if !vector_store.needs_embedding(
                    &chunk.stable_label,
                    &digest,
                    model,
                    model_version,
                    strategy_version,
                )? {
                    valid += 1;
                }
            }
        }
        let stale_revision_embeddings = vector_store.stale_count(
            &current,
            model,
            model_version,
            strategy_version,
            library_id,
        )?;
        let vector_store_bytes = std::fs::metadata(vector_store.path())
            .map(|metadata| metadata.len())
            .unwrap_or(0);
        Ok(SemanticIndexStatus {
            current_chunks,
            valid_embeddings: valid,
            missing_or_obsolete_embeddings: current_chunks.saturating_sub(valid),
            stale_revision_embeddings,
            vector_store_bytes,
        })
    }

    /// Semantically indexes only when invoked. Completed batches are persisted atomically and reused on restart.
    pub fn index_semantic(
        &self,
        vector_store: &mut SqliteVectorStore,
        provider: &impl EmbeddingProvider,
        options: &SemanticIndexOptions,
        authorization: DisclosureAuthorization,
        cancellation: &CancellationToken,
        mut progress: impl FnMut(SemanticIndexProgress),
    ) -> Result<SemanticIndexReport, AiError> {
        if options.embedding_model.trim().is_empty()
            || options.embedding_model_version.trim().is_empty()
            || options.strategy_version == 0
        {
            return Err(AiError::InvalidConfiguration(
                "embedding model identity and strategy version are required".into(),
            ));
        }
        if provider.model_id() != options.embedding_model
            || provider.model_version() != options.embedding_model_version
        {
            return Err(AiError::InvalidConfiguration(
                "embedding model identity does not match the provider".into(),
            ));
        }
        let batch_size = options.batch_size.clamp(1, 256);
        let store = self
            .store()
            .map_err(|error| AiError::Storage(error.to_string()))?;
        let total = store
            .count_embedding_chunks(options.library_id.as_deref())
            .map_err(|error| AiError::Storage(error.to_string()))?;
        let mut report = SemanticIndexReport {
            total,
            ..SemanticIndexReport::default()
        };
        let mut offset = 0u64;
        let mut completed = 0u64;
        loop {
            if cancellation.is_cancelled() {
                report.cancelled = true;
                break;
            }
            let chunks = store
                .list_embedding_chunks(500, offset, options.library_id.as_deref())
                .map_err(|error| AiError::Storage(error.to_string()))?;
            if chunks.is_empty() {
                break;
            }
            offset += chunks.len() as u64;
            let mut pending = Vec::new();
            for chunk in chunks {
                completed += 1;
                let sha = content_sha256(&chunk.text);
                let source_ref = chunk.stable_label.clone();
                if !vector_store.needs_embedding(
                    &source_ref,
                    &sha,
                    &options.embedding_model,
                    &options.embedding_model_version,
                    options.strategy_version,
                )? {
                    report.reused += 1;
                    progress(SemanticIndexProgress {
                        completed,
                        total,
                        indexed: report.indexed,
                        reused: report.reused,
                        current_label: source_ref,
                    });
                    continue;
                }
                let line_range = parse_line_range(&chunk.locator);
                let reference = SourceReference {
                    source_ref,
                    stable_label: chunk.stable_label,
                    namespace: if chunk.source_type == "SOURCE_CODE" {
                        Namespace::Code
                    } else {
                        Namespace::Documentation
                    },
                    workspace_id: Some(chunk.library_id),
                    document_id: Some(chunk.document_id),
                    title: chunk.title,
                    producer: chunk.producer,
                    architecture: chunk.architecture,
                    revision: chunk.revision,
                    technology: None,
                    source_refs: None,
                    document_sha256: chunk.document_sha256,
                    content_sha256: sha,
                    path: chunk.path,
                    locator: chunk.locator,
                    physical_page: chunk.physical_page,
                    printed_page: chunk.printed_page,
                    section: chunk.section,
                    commit_sha: None,
                    line_start: line_range.map(|range| range.0),
                    line_end: line_range.map(|range| range.1),
                };
                pending.push((reference, chunk.text));
                if pending.len() == batch_size {
                    index_batch(
                        IndexBatchContext {
                            store: vector_store,
                            provider,
                            options,
                            authorization,
                            cancellation,
                            report: &mut report,
                            progress: &mut progress,
                        },
                        std::mem::take(&mut pending),
                        completed,
                        total,
                    )?;
                    if report.cancelled {
                        break;
                    }
                }
            }
            if report.cancelled {
                break;
            }
            if !pending.is_empty() {
                index_batch(
                    IndexBatchContext {
                        store: vector_store,
                        provider,
                        options,
                        authorization,
                        cancellation,
                        report: &mut report,
                        progress: &mut progress,
                    },
                    pending,
                    completed,
                    total,
                )?;
            }
        }
        Ok(report)
    }

    pub fn hybrid_rag_search(
        &self,
        vector_store: &SqliteVectorStore,
        provider: &impl EmbeddingProvider,
        query: &str,
        options: &HybridSearchOptions,
        authorization: DisclosureAuthorization,
        cancellation: &CancellationToken,
    ) -> Result<HybridSearchResult, AiError> {
        if query.trim().is_empty() {
            return Err(AiError::InvalidConfiguration(
                "search query is empty".into(),
            ));
        }
        let search_queries = decompose_search_query(query);
        let query_batch_size = provider.max_batch_size().clamp(1, 256);
        let mut query_vectors = Vec::new();
        for batch in search_queries.chunks(query_batch_size) {
            query_vectors.extend(provider.embed_batch(batch, authorization, cancellation)?);
        }
        if query_vectors.len() != search_queries.len() {
            return Err(AiError::InvalidResponse(
                "query embedding count does not match decomposed query count".into(),
            ));
        }
        let mode = options.mode.unwrap_or(SearchMode::DocumentationAndCode);
        let max_results = options.max_results.clamp(1, 1000);
        let context_options = ContextPackOptions {
            max_results: (max_results.saturating_mul(2)) as u64,
            max_chars: options.max_context_tokens.saturating_mul(8).max(2048),
            producer: options.producer.clone(),
            architecture: options.architecture.clone(),
            revision: options.revision.clone(),
            workspace_id: options.workspace_id.clone(),
            technology: options.technology.clone(),
            namespace: match mode {
                SearchMode::Documentation => ContextNamespace::Documents,
                SearchMode::Code => ContextNamespace::Code,
                SearchMode::DocumentationAndCode => ContextNamespace::Combined,
            },
        };
        let mut lexical_by_label = BTreeMap::new();
        for search_query in &search_queries {
            let query_hits = match mode {
                SearchMode::Code => self
                    .search_code(search_query, max_results as u64)
                    .map_err(|error| AiError::Storage(error.to_string()))?
                    .into_iter()
                    .map(|hit| {
                        let view = self
                            .resolve_label(&hit.stored_label)
                            .map_err(|error| AiError::Storage(error.to_string()))?
                            .ok_or_else(|| {
                                AiError::InvalidResponse(
                                    "code search reference could not be resolved".into(),
                                )
                            })?;
                        Ok(crate::ContextPackItem {
                            label: hit.stable_label,
                            document: view.metadata,
                            locator: view.locator,
                            excerpt: view.excerpt,
                            pages: view.pages,
                            source_type: hit.source_type,
                            workspace_id: hit.library_id,
                            sha256: hit.sha256,
                            code_line_range: parse_line_range(&hit.locator),
                        })
                    })
                    .collect::<Result<Vec<_>, AiError>>()?,
                SearchMode::Documentation | SearchMode::DocumentationAndCode => self
                    .context_pack(search_query, &context_options)
                    .map_err(|error| AiError::Storage(error.to_string()))?,
            };
            for hit in query_hits {
                lexical_by_label.entry(hit.label.clone()).or_insert(hit);
            }
        }
        let mut lexical = Vec::new();
        for hit in lexical_by_label.into_values() {
            if options
                .workspace_id
                .as_deref()
                .is_some_and(|id| id != hit.workspace_id)
            {
                continue;
            }
            if options
                .source_refs
                .as_ref()
                .is_some_and(|refs| !refs.contains(&hit.label))
            {
                continue;
            }
            if mode == SearchMode::Documentation && hit.source_type == "SOURCE_CODE" {
                continue;
            }
            if mode == SearchMode::Code && hit.source_type != "SOURCE_CODE" {
                continue;
            }
            if !matches_optional(
                options.producer.as_deref(),
                Some(hit.document.producer.as_str()),
            ) || !matches_optional(
                options.revision.as_deref(),
                hit.document.revision.as_deref(),
            ) {
                continue;
            }
            let actual_sha = content_sha256(&hit.excerpt);
            let reference = SourceReference {
                source_ref: hit.label.clone(),
                stable_label: hit.label.clone(),
                namespace: if hit.source_type == "SOURCE_CODE" {
                    Namespace::Code
                } else {
                    Namespace::Documentation
                },
                workspace_id: Some(hit.workspace_id),
                document_id: Some(hit.document.id.clone()),
                title: hit.document.title.clone(),
                producer: Some(hit.document.producer.clone()),
                architecture: hit.document.architecture.clone(),
                revision: hit.document.revision.clone(),
                technology: options.technology.clone(),
                source_refs: None,
                document_sha256: hit.document.sha256.clone(),
                content_sha256: actual_sha,
                path: hit.document.path.clone(),
                locator: hit.locator.clone(),
                physical_page: hit.pages.first().and_then(|page| page.physical_page),
                printed_page: hit.pages.first().and_then(|page| page.printed_page.clone()),
                section: hit.pages.first().and_then(|page| page.section.clone()),
                commit_sha: None,
                line_start: hit.code_line_range.map(|range| range.0),
                line_end: hit.code_line_range.map(|range| range.1),
            };
            lexical.push(LexicalCandidate {
                reference,
                text: hit.excerpt,
                rank_score: 1.0 / (1.0 + lexical.len() as f32),
            });
        }
        let filters = VectorFilters {
            namespace: match mode {
                SearchMode::Documentation => Some(Namespace::Documentation),
                SearchMode::Code => Some(Namespace::Code),
                SearchMode::DocumentationAndCode => None,
            },
            workspace_id: options.workspace_id.clone(),
            producer: options.producer.clone(),
            architecture: options.architecture.clone(),
            revision: options.revision.clone(),
            technology: options.technology.clone(),
            source_refs: options.source_refs.clone(),
            current_content: None,
        };
        let model = provider.model_id();
        let mut semantic_by_label = BTreeMap::<String, studio_ai::VectorMatch>::new();
        for query_vector in query_vectors {
            for candidate in vector_store.search_exact(
                &query_vector,
                model,
                &options.embedding_model_version,
                options.strategy_version,
                &filters,
                max_results,
            )? {
                let key = candidate.record.reference.source_ref.clone();
                if semantic_by_label
                    .get(&key)
                    .is_none_or(|current: &studio_ai::VectorMatch| {
                        candidate.cosine_score > current.cosine_score
                    })
                {
                    semantic_by_label.insert(key, candidate);
                }
            }
        }
        let mut semantic_matches = semantic_by_label.into_values().collect::<Vec<_>>();
        semantic_matches.sort_by(|left, right| right.cosine_score.total_cmp(&left.cosine_score));
        semantic_matches.truncate(max_results);
        let mut semantic = Vec::new();
        for candidate in semantic_matches {
            let Some(document_id) = candidate.record.reference.document_id.as_deref() else {
                continue;
            };
            let Some(current) = self
                .document(document_id)
                .map_err(|error| AiError::Storage(error.to_string()))?
            else {
                continue;
            };
            if current.sha256.as_deref() == candidate.record.reference.document_sha256.as_deref() {
                semantic.push(candidate);
            }
        }
        let lexical_count = lexical.len();
        let semantic_count = semantic.len();
        let mut ranked = hybrid_rank(lexical, semantic, max_results);
        if options.source_refs.is_none() {
            let store = self
                .store()
                .map_err(|error| AiError::Storage(error.to_string()))?;
            let mut labels = ranked
                .iter()
                .map(|item| item.reference.stable_label.clone())
                .collect::<HashSet<_>>();
            let seeds = ranked
                .iter()
                .take(3)
                .map(|item| item.reference.stable_label.clone())
                .collect::<Vec<_>>();
            for label in seeds {
                for chunk in store
                    .adjacent_embedding_chunks(&label, 1, 1, options.workspace_id.as_deref())
                    .map_err(|error| AiError::Storage(error.to_string()))?
                {
                    if !labels.insert(chunk.stable_label.clone()) {
                        continue;
                    }
                    let line_range = parse_line_range(&chunk.locator);
                    ranked.push(studio_ai::HybridCandidate {
                        citation_id: String::new(),
                        reference: SourceReference {
                            source_ref: chunk.stable_label.clone(),
                            stable_label: chunk.stable_label,
                            namespace: if chunk.source_type == "SOURCE_CODE" {
                                Namespace::Code
                            } else {
                                Namespace::Documentation
                            },
                            workspace_id: Some(chunk.library_id),
                            document_id: Some(chunk.document_id),
                            title: chunk.title,
                            producer: chunk.producer,
                            architecture: chunk.architecture,
                            revision: chunk.revision,
                            technology: options.technology.clone(),
                            source_refs: None,
                            document_sha256: chunk.document_sha256,
                            content_sha256: content_sha256(&chunk.text),
                            path: chunk.path,
                            locator: chunk.locator,
                            physical_page: chunk.physical_page,
                            printed_page: chunk.printed_page,
                            section: chunk.section,
                            commit_sha: None,
                            line_start: line_range.map(|range| range.0),
                            line_end: line_range.map(|range| range.1),
                        },
                        text: chunk.text,
                        lexical_score: None,
                        semantic_score: None,
                        rank_score: 0.0,
                    });
                }
            }
        }
        let question_budget = studio_ai::estimate_tokens(query)
            + studio_ai::estimate_tokens(rag_system_prompt())
            + 256;
        let reserved = options
            .reserved_output_tokens
            .saturating_add(question_budget)
            .saturating_add(options.additional_prompt_tokens);
        let context = build_context(
            ranked,
            options.max_context_tokens,
            reserved,
            provider.context_window() as usize,
        );
        Ok(HybridSearchResult {
            context,
            lexical_results: lexical_count,
            semantic_results: semantic_count,
        })
    }

    pub fn generate_rag_answer(
        provider: &impl GenerationProvider,
        question: &str,
        context: &BuiltContext,
        authorization: DisclosureAuthorization,
        cancellation: &CancellationToken,
        mut on_text: impl FnMut(&str),
    ) -> Result<GeneratedAnswer, AiError> {
        let user =
            build_rag_user_prompt(question, context).map_err(AiError::InvalidConfiguration)?;
        let mut complete = String::new();
        provider.generate_stream(
            rag_system_prompt(),
            &user,
            authorization,
            cancellation,
            &mut |part| {
                complete.push_str(part);
                on_text(part);
            },
        )?;
        let citations = validate_citations(&complete, context);
        let safe_text = sanitize_unverified_citations(&complete, context);
        Ok(GeneratedAnswer {
            text: safe_text,
            citations: citations.valid,
            unknown_citation_ids: citations.unknown_ids,
            provider_id: provider.provider_id().into(),
            model_id: provider.model_id().into(),
        })
    }
}

fn matches_optional(filter: Option<&str>, actual: Option<&str>) -> bool {
    filter.is_none_or(|expected| actual.is_some_and(|value| value.eq_ignore_ascii_case(expected)))
}

fn decompose_search_query(query: &str) -> Vec<String> {
    let mut queries = vec![query.trim().to_owned()];
    for sentence in query.split(['?', ';', '\n', '!']) {
        let sentence = sentence.trim().trim_matches(['.', ':']).trim();
        if sentence.len() < 4 {
            continue;
        }
        let clauses = sentence
            .split([','])
            .flat_map(|clause| clause.split(" and ").flat_map(|part| part.split(" e ")))
            .map(str::trim)
            .filter(|part| part.len() >= 4);
        for clause in clauses {
            if !queries
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(clause))
            {
                queries.push(clause.to_owned());
                if queries.len() == 8 {
                    return queries;
                }
            }
        }
    }
    queries
}

struct IndexBatchContext<'a, P, F> {
    store: &'a mut SqliteVectorStore,
    provider: &'a P,
    options: &'a SemanticIndexOptions,
    authorization: DisclosureAuthorization,
    cancellation: &'a CancellationToken,
    report: &'a mut SemanticIndexReport,
    progress: &'a mut F,
}

fn index_batch<P: EmbeddingProvider, F: FnMut(SemanticIndexProgress)>(
    context: IndexBatchContext<'_, P, F>,
    batch: Vec<(SourceReference, String)>,
    completed: u64,
    total: u64,
) -> Result<(), AiError> {
    if context.cancellation.is_cancelled() {
        context.report.cancelled = true;
        return Ok(());
    }
    let texts = batch
        .iter()
        .map(|(_, text)| text.clone())
        .collect::<Vec<_>>();
    let vectors =
        match context
            .provider
            .embed_batch(&texts, context.authorization, context.cancellation)
        {
            Ok(vectors) => vectors,
            Err(AiError::Cancelled) => {
                context.report.cancelled = true;
                return Ok(());
            }
            Err(error) => return Err(error),
        };
    if vectors.len() != batch.len() {
        return Err(AiError::InvalidResponse(
            "embedding result count does not match batch size".into(),
        ));
    }
    let dimension = vectors.first().map_or(0, Vec::len);
    let mut records = Vec::with_capacity(batch.len());
    for ((reference, text), vector) in batch.into_iter().zip(vectors) {
        if vector.len() != dimension {
            return Err(AiError::DimensionMismatch {
                expected: dimension,
                actual: vector.len(),
            });
        }
        records.push(EmbeddingRecord {
            reference,
            text,
            embedding_model: context.options.embedding_model.clone(),
            embedding_model_version: context.options.embedding_model_version.clone(),
            strategy_version: context.options.strategy_version,
            vector,
        });
    }
    context.store.upsert_batch(&records)?;
    context.report.indexed += records.len() as u64;
    (context.progress)(SemanticIndexProgress {
        completed,
        total,
        indexed: context.report.indexed,
        reused: context.report.reused,
        current_label: records
            .last()
            .map(|record| record.reference.stable_label.clone())
            .unwrap_or_default(),
    });
    Ok(())
}

fn parse_line_range(locator: &str) -> Option<(u64, u64)> {
    let range = locator.split_once("#lines:")?.1.split('#').next()?;
    let (start, end) = range.split_once('-')?;
    let start = start.parse().ok()?;
    let end = end.parse().ok()?;
    (start > 0 && end >= start).then_some((start, end))
}

#[cfg(test)]
mod query_tests {
    use super::decompose_search_query;

    #[test]
    fn articulated_query_keeps_original_and_searches_each_technical_subtopic() {
        let query = "Compare APIC ID width, DFR behavior; explain xAPIC to x2APIC transition and ICR IPI delivery";
        let parts = decompose_search_query(query);
        assert_eq!(parts[0], query);
        assert!(parts.iter().any(|part| part.contains("APIC ID width")));
        assert!(parts.iter().any(|part| part.contains("DFR behavior")));
        assert!(
            parts
                .iter()
                .any(|part| part.contains("xAPIC to x2APIC transition"))
        );
        assert!(parts.iter().any(|part| part.contains("ICR IPI delivery")));
        assert!(parts.len() <= 8);
    }
}
