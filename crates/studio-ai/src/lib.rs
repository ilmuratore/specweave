mod assistant;
mod provider;
mod rag;
mod vector_store;

pub use assistant::{
    AssistantContext, AssistantContextItem, AssistantMode, Conversation, ConversationMessage,
    ConversationStore, PatchApplyError, PatchFile, PatchPlan, apply_patch_plan,
    build_assistant_context, preview_patch,
};

pub use provider::{
    AiError, DisclosureAuthorization, EmbeddingProvider, EphemeralApiToken, GenerationProvider,
    ModelDescriptor, ProviderCapabilities, ProviderClient, ProviderConfig, ProviderKind,
};
pub use rag::{
    BuiltContext, CitationValidation, CitationValidationScope, HybridCandidate, LexicalCandidate,
    TokenEstimateMethod, ValidatedCitation, build_context, build_rag_user_prompt, estimate_tokens,
    hybrid_rank, rag_system_prompt, sanitize_unverified_citations, validate_citations,
};
pub use vector_store::{
    EmbeddingDocument, EmbeddingRecord, Namespace, SourceReference, SqliteVectorStore,
    VECTOR_SCHEMA_VERSION, VectorFilters, VectorMatch, cosine_similarity,
};

pub const EMBEDDING_STRATEGY_VERSION: u32 = 1;

pub fn content_sha256(text: &str) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(text.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}
