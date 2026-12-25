//! The documentation engine of SpecWeave: reads a `torven-docs` library (the PDF catalog and
//! the mirror of Torven's documentation), indexes it in SQLite with FTS5 and answers searches
//! with citations in the format of Torven's GOVERNANCE.

mod index;
mod library;
mod markdown;
mod paragraphs;
mod pdf;
pub mod rerank;
pub mod tools;

pub use index::{
    ExtractQuery, Extraction, Facets, HIGHLIGHT_END, HIGHLIGHT_START, Index, IndexStatus,
    IndexedDocument, IndexedPage, Passage, SearchHit, SearchQuery, UpdateProgress, UpdateReport,
    citation, fts_query,
};
pub use library::{FileProblem, Library, Mirror, Source, SourceKind};
pub use pdf::{Bookmark, PdfEngine, RenderedPage};
