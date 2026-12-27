//! The documentation engine of SpecWeave: reads a documentation library (the PDF catalog and,
//! if present, the mirror of a project's documentation), indexes it in SQLite with FTS5 and
//! answers searches with citations.

mod index;
mod library;
pub mod llm;
mod markdown;
mod paragraphs;
mod pdf;
pub mod tools;

pub use index::{
    ExtractQuery, Extraction, Facets, HIGHLIGHT_END, HIGHLIGHT_START, Helpers, Index, IndexStatus,
    IndexedDocument, IndexedPage, Meaning, Passage, SearchHit, SearchQuery, UpdateProgress,
    UpdateReport, VectorProgress, VectorSet, VectorsKey, citation, fts_query, paragraph_text,
};
pub use library::{FileProblem, Library, Mirror, Source, SourceKind};
pub use pdf::{Bookmark, PdfEngine, RenderedPage};
