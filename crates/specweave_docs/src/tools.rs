//! The documentation tools offered to agents, shared by the built-in agent and the MCP server
//! so that both return the same text.

use std::fmt::Write as _;

use anyhow::{Result, anyhow};

use crate::{HIGHLIGHT_END, HIGHLIGHT_START, Index, SearchQuery, SourceKind, citation};

pub const SEARCH_TOOL_NAME: &str = "docs_search";
pub const READ_PAGE_TOOL_NAME: &str = "docs_read_page";

pub const SEARCH_TOOL_DESCRIPTION: &str = "Searches the documentation library of Torven: vendor \
manuals and specifications (Intel, AMD, UEFI, ACPI, PCI, USB, VirtIO, TCG, Khronos and others) \
and Torven's own documentation (ADRs, designs, trackers). Use it instead of searching the web for \
hardware and specification details.\n\nThe results are short snippets, not enough to rely on: \
before stating values, offsets, bits, sequences or conditions, read each page you use with \
`docs_read_page`, and the following page too when a table or section continues. Quote the \
citation of every page you read, such as `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400). Words are \
all required; use \"double quotes\" for exact phrases and a trailing `*` for prefixes.";

pub const READ_PAGE_TOOL_DESCRIPTION: &str = "Reads one page of a PDF of the documentation \
library, or one section of a document of Torven, as found by `docs_search`. Returns the text \
exactly as indexed, with its citation. When a table or section continues past the end of the \
page, read the next page as well.";

/// The working prompt for agents on Torven, offered as the MCP prompt [`AGENT_PROMPT_NAME`] and
/// by the `docs: copy agent prompt` action.
pub const AGENT_PROMPT: &str = include_str!("agent_prompt.md");
pub const AGENT_PROMPT_NAME: &str = "torven";
pub const AGENT_PROMPT_DESCRIPTION: &str =
    "Rules for working on Torven: sources, citations, roles, project rules and Git";

pub const DEFAULT_SEARCH_RESULTS: u32 = 10;
pub const MAX_SEARCH_RESULTS: u32 = 30;
/// Long pages are cut so that one read does not fill the context window.
pub const MAX_PAGE_CHARACTERS: usize = 16_000;

/// Runs `docs_search`: the results as text, one numbered entry per page.
pub fn search(
    index: &Index,
    query: &str,
    vendor: Option<String>,
    limit: Option<u32>,
) -> Result<String> {
    let limit = limit
        .unwrap_or(DEFAULT_SEARCH_RESULTS)
        .clamp(1, MAX_SEARCH_RESULTS);
    let hits = index.search(&SearchQuery {
        text: query.to_string(),
        vendor,
        limit: usize::try_from(limit).unwrap_or(usize::MAX),
        ..Default::default()
    })?;
    if hits.is_empty() {
        return Ok(format!("No results for “{query}”."));
    }
    let mut output = String::new();
    for (number, hit) in (1..).zip(&hits) {
        let location = match hit.kind {
            SourceKind::Pdf => format!("page {}", hit.page),
            SourceKind::Markdown => format!("section {}", hit.page),
        };
        writeln!(
            output,
            "{number}. {}\n   {} — id `{}`, {location}\n   {}",
            hit.citation(),
            hit.title,
            hit.key,
            plain_snippet(&hit.snippet)
        )?;
    }
    Ok(output)
}

/// Runs `docs_read_page`: the citation, the document title and the page text.
pub fn read_page(index: &Index, id: &str, page: u32) -> Result<String> {
    let document = index
        .document(id)?
        .ok_or_else(|| anyhow!("`{id}` is not in the documentation library"))?;
    let indexed_page = index.page(id, page)?.ok_or_else(|| {
        anyhow!(
            "`{id}` has {} pages; page {page} does not exist",
            document.pages
        )
    })?;
    let citation = citation(
        document.kind,
        &document.key,
        &document.revision,
        indexed_page.section.as_deref(),
        indexed_page.number,
    );
    let mut text = indexed_page.text;
    if let Some((cut, _)) = text.char_indices().nth(MAX_PAGE_CHARACTERS) {
        text.truncate(cut);
        text.push_str("\n[page cut]");
    }
    Ok(format!("{citation}\n{}\n\n{text}", document.title))
}

/// The snippet on one line, with runs of white space collapsed and highlighted terms in bold.
fn plain_snippet(snippet: &str) -> String {
    let mut text = String::with_capacity(snippet.len());
    for character in snippet.chars() {
        match character {
            HIGHLIGHT_START | HIGHLIGHT_END => text.push_str("**"),
            character if character.is_whitespace() => {
                if !text.ends_with(' ') {
                    text.push(' ');
                }
            }
            character => text.push(character),
        }
    }
    text.trim().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_are_flattened_with_bold_terms() {
        assert_eq!(plain_snippet(" a \u{2}b\u{3}\r\n c "), "a **b** c");
    }
}
