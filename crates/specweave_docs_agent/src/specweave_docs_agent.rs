//! Agent tools that search the documentation library and read its pages, with citations in
//! the format of Torven's GOVERNANCE.

use std::{fmt::Write as _, sync::Arc};

use agent::{AgentTool, ToolCallEventStream, ToolInput};
use agent_client_protocol::v2::schema as acp;
use anyhow::Result;
use gpui::{App, SharedString, Task};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use specweave_docs::{HIGHLIGHT_END, HIGHLIGHT_START, SearchQuery, SourceKind, citation};
use specweave_docs_ui::DocsStore;

const DEFAULT_RESULTS: u32 = 10;
const MAX_RESULTS: u32 = 30;
/// Long pages are cut so that one read does not fill the context window.
const MAX_PAGE_CHARACTERS: usize = 16_000;

pub fn init(cx: &mut App) {
    agent::register_additional_tools(cx, |thread, _| {
        thread.add_tool(DocsSearchTool);
        thread.add_tool(DocsReadPageTool);
    });
}

/// Searches the documentation library of Torven: vendor manuals and specifications (Intel,
/// AMD, UEFI, ACPI, PCI, USB, VirtIO, TCG, Khronos and others) and Torven's own documentation
/// (ADRs, designs, trackers).
///
/// Every result has a citation such as `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400). Quote
/// these citations when you rely on a document, and read the page with `docs_read_page`
/// before stating details from it. Words are all required; use "double quotes" for exact
/// phrases and a trailing `*` for prefixes.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocsSearchToolInput {
    /// The words to search for, for example `microcode update header` or `"extended signature table"`.
    pub query: String,
    /// Only documents of this vendor, for example `Intel`, `AMD` or `Torven`.
    #[serde(default)]
    pub vendor: Option<String>,
    /// How many results to return (default 10, at most 30).
    #[serde(default)]
    pub limit: Option<u32>,
}

pub struct DocsSearchTool;

impl AgentTool for DocsSearchTool {
    type Input = DocsSearchToolInput;
    type Output = String;

    const NAME: &'static str = "docs_search";

    fn kind() -> acp::ToolKind {
        acp::ToolKind::Search
    }

    fn initial_title(
        &self,
        input: Result<Self::Input, serde_json::Value>,
        _cx: &mut App,
    ) -> SharedString {
        match input {
            Ok(input) => format!("Search documentation for “{}”", input.query).into(),
            Err(_) => "Search documentation".into(),
        }
    }

    fn run(
        self: Arc<Self>,
        input: ToolInput<Self::Input>,
        _event_stream: ToolCallEventStream,
        cx: &mut App,
    ) -> Task<Result<Self::Output, Self::Output>> {
        let store = DocsStore::global(cx);
        cx.spawn(async move |cx| {
            let input = input.recv().await.map_err(|error| error.to_string())?;
            let limit = input.limit.unwrap_or(DEFAULT_RESULTS).clamp(1, MAX_RESULTS);
            let query = SearchQuery {
                text: input.query.clone(),
                vendor: input.vendor,
                limit: usize::try_from(limit).unwrap_or(usize::MAX),
                ..Default::default()
            };
            let hits = store
                .read_with(cx, |store, cx| store.search(query, cx))
                .await
                .map_err(|error| format!("{error:#}"))?;
            if hits.is_empty() {
                return Ok(format!("No results for “{}”.", input.query));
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
                )
                .ok();
            }
            Ok(output)
        })
    }
}

/// Reads one page of a PDF of the documentation library, or one section of a document of
/// Torven, as found by `docs_search`. Returns the text with its citation.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct DocsReadPageToolInput {
    /// The document id from `docs_search`: a catalog id such as `intel-sdm-vol3a`, or a path
    /// such as `docs/adr/ADR-9101.md`.
    pub id: String,
    /// The page of a PDF, or the section number of a Markdown document, starting at 1.
    pub page: u32,
}

pub struct DocsReadPageTool;

impl AgentTool for DocsReadPageTool {
    type Input = DocsReadPageToolInput;
    type Output = String;

    const NAME: &'static str = "docs_read_page";

    fn kind() -> acp::ToolKind {
        acp::ToolKind::Read
    }

    fn initial_title(
        &self,
        input: Result<Self::Input, serde_json::Value>,
        _cx: &mut App,
    ) -> SharedString {
        match input {
            Ok(input) => format!("Read {} page {}", input.id, input.page).into(),
            Err(_) => "Read documentation page".into(),
        }
    }

    fn run(
        self: Arc<Self>,
        input: ToolInput<Self::Input>,
        _event_stream: ToolCallEventStream,
        cx: &mut App,
    ) -> Task<Result<Self::Output, Self::Output>> {
        let store = DocsStore::global(cx);
        cx.spawn(async move |cx| {
            let input = input.recv().await.map_err(|error| error.to_string())?;
            let (document, page) = store.read_with(cx, |store, cx| {
                (
                    store.document(input.id.clone(), cx),
                    store.page(input.id.clone(), input.page, cx),
                )
            });
            let document = document
                .await
                .map_err(|error| format!("{error:#}"))?
                .ok_or_else(|| format!("`{}` is not in the documentation library", input.id))?;
            let page = page
                .await
                .map_err(|error| format!("{error:#}"))?
                .ok_or_else(|| {
                    format!(
                        "`{}` has {} pages; page {} does not exist",
                        input.id, document.pages, input.page
                    )
                })?;
            let citation = citation(
                document.kind,
                &document.key,
                &document.revision,
                page.section.as_deref(),
                page.number,
            );
            let mut text = page.text;
            if let Some((cut, _)) = text.char_indices().nth(MAX_PAGE_CHARACTERS) {
                text.truncate(cut);
                text.push_str("\n[page cut]");
            }
            Ok(format!("{citation}\n{}\n\n{text}", document.title))
        })
    }
}

/// The snippet on one line, with highlighted terms in bold.
fn plain_snippet(snippet: &str) -> String {
    snippet
        .chars()
        .map(|character| match character {
            HIGHLIGHT_START | HIGHLIGHT_END => "**".to_string(),
            '\n' | '\r' | '\t' => " ".to_string(),
            character => character.to_string(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snippets_are_flattened_with_bold_terms() {
        assert_eq!(plain_snippet("a \u{2}b\u{3}\nc"), "a **b** c");
    }
}
