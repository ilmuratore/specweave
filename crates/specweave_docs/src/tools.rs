//! The documentation tools offered to agents, shared by the built-in agent and the MCP server
//! so that both return the same text.

use std::fmt::Write as _;

use anyhow::{Result, anyhow};

use crate::{
    ExtractQuery, HIGHLIGHT_END, HIGHLIGHT_START, Helpers, Index, Meaning, SearchQuery, SourceKind,
    citation,
    llm::Rerank,
    refs::{
        CodeIndex, CodeQuery, IndexedCodeFile, LicenseClass, MAX_READ_LINES, code_citation,
        contamination::{self, ComparedFile},
    },
};

pub const SEARCH_TOOL_NAME: &str = "docs_search";
pub const READ_PAGE_TOOL_NAME: &str = "docs_read_page";
pub const EXTRACT_TOOL_NAME: &str = "docs_extract";
pub const REFS_SEARCH_TOOL_NAME: &str = "refs_search";
pub const REFS_READ_TOOL_NAME: &str = "refs_read";
pub const REFS_COMPARE_TOOL_NAME: &str = "refs_compare";

pub const REFS_COMPARE_TOOL_DESCRIPTION: &str = "The contamination check of a clean room: \
compares files of the project (new code, or a specification in Markdown) with the code of the code \
library you may read, and reports where they share text: `verbatim` (the same tokens), `renamed` \
(the same code with names changed) and `comment` (the same words in comments or prose), each with \
the lines of the file and the citation of the reference, never the reference text. It also lists \
long rare names shared with the reference and, for a specification, the checks of its header and \
its code blocks. A clean report does not prove that nothing was copied, and a match needs a \
person's judgement: names and layouts that come from a manual match too.";

/// The most files one `refs_compare` reads.
pub const MAX_COMPARED_FILES: usize = 50;
/// Files past this size are not compared.
pub const MAX_COMPARED_BYTES: u64 = 1 << 20;

pub const REFS_SEARCH_TOOL_DESCRIPTION: &str = "Searches the code reference library: source code \
of other projects, each pinned to a commit, split into functions, types, macros and runs of lines. \
Search by the name of a function, type, macro, register or constant (`xhci_ring_alloc`, \
`XhcCreateUsbHc`), by words of such names (`create usb`) or by words of the code and its comments. \
Pieces with all the words come first; when none has them all, those with some of them, the best \
first. Use \"double quotes\" for exact phrases and a trailing `*` for prefixes. The results are short snippets: read the code you use with `refs_read`, and quote its citation, \
such as `edk2-xhci@<commit>:MdeModulePkg/Bus/Pci/XhciDxe/Xhci.c:120-180`.";

pub const REFS_READ_TOOL_DESCRIPTION: &str = "Reads lines of a file of the code reference \
library, as found by `refs_search`, with line numbers and the citation. With only a start line it \
returns the whole function, type or macro that the line is in. At most 400 lines at a time; \
when the code continues, read again from the line given.";

pub const DEFAULT_REFS_RESULTS: u32 = 10;
pub const MAX_REFS_RESULTS: u32 = 30;

pub const EXTRACT_TOOL_DESCRIPTION: &str = "Answers a technical question about hardware or \
specifications with the paragraphs of the project's documentation library that match it best, \
copied exactly as they appear in the manuals and in the project's own documentation, each page with \
its citation. Table rows come whole, with the caption of their table, and text that continues \
across a page break comes with its continuation. Use it first for details such as fields, \
offsets, bits, registers, sequences and conditions; ask in the words of the manuals (English) for \
the best matches. Quote the citations of the passages you use; when the passages leave something \
open, read the whole page with `docs_read_page`.";

pub const SEARCH_TOOL_DESCRIPTION: &str = "Searches the project's documentation library: vendor \
manuals and specifications (Intel, AMD, UEFI, ACPI, PCI, USB, VirtIO, TCG, Khronos and others) \
and the project's own documentation (decisions, designs, trackers). Use it instead of searching the web for \
hardware and specification details; for the paragraphs that answer a question, use \
`docs_extract`.\n\nThe results are short snippets, not enough to rely on: \
before stating values, offsets, bits, sequences or conditions, read each page you use with \
`docs_read_page`, and the following page too when a table or section continues. Quote the \
citation of every page you read, such as `intel-sdm-vol3a` rev. 093 §12.11.1 (p. 400). Words are \
all required; use \"double quotes\" for exact phrases and a trailing `*` for prefixes.";

pub const READ_PAGE_TOOL_DESCRIPTION: &str = "Reads one page of a PDF of the documentation \
library, or one section of a document of the project, as found by `docs_search`. Returns the text \
exactly as indexed, with its citation. When a table or section continues past the end of the \
page, read the next page as well.";

/// How to use the documentation library, offered as the MCP prompt [`AGENT_PROMPT_NAME`] and
/// by the `docs: copy agent prompt` action.
pub const AGENT_PROMPT: &str = include_str!("agent_prompt.md");
pub const AGENT_PROMPT_NAME: &str = "library";
pub const AGENT_PROMPT_DESCRIPTION: &str =
    "How to use the documentation library: which tool to use, reading pages and citing sources";

pub const DEFAULT_EXTRACT_PARAGRAPHS: u32 = 12;
pub const MAX_EXTRACT_PARAGRAPHS: u32 = 40;
/// Passages past this length are left out, whole, so that one answer does not fill the context
/// window.
pub const MAX_EXTRACT_CHARACTERS: usize = 24_000;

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

/// What helps one `docs_extract`, or why it is not available.
pub struct ExtractHelp<'a> {
    pub reranker: std::result::Result<&'a mut dyn Rerank, String>,
    pub meaning: std::result::Result<Meaning<'a>, String>,
}

/// Runs `docs_extract`: the passages that answer `question`, one block per page with its
/// citation and the paragraphs in reading order.
pub fn extract(
    index: &Index,
    question: &str,
    vendor: Option<String>,
    limit: Option<u32>,
    help: ExtractHelp<'_>,
) -> Result<String> {
    let limit = limit
        .unwrap_or(DEFAULT_EXTRACT_PARAGRAPHS)
        .clamp(1, MAX_EXTRACT_PARAGRAPHS);
    let query = ExtractQuery {
        text: question.to_string(),
        vendor,
        limit: usize::try_from(limit).unwrap_or(usize::MAX),
    };
    let (reranker, no_reranker) = match help.reranker {
        Ok(reranker) => (Some(reranker), None),
        Err(reason) => (None, Some(reason)),
    };
    let (meaning, no_meaning) = match help.meaning {
        Ok(meaning) => (Some(meaning), None),
        Err(reason) => (None, Some(reason)),
    };
    let extraction = index.extract(&query, Helpers { reranker, meaning })?;
    let passages = extraction.passages;
    if passages.is_empty() {
        return Ok(format!("No passages for “{question}”."));
    }
    let no_reranker = no_reranker.or(extraction.rerank_error);
    let ranking = match (no_meaning, no_reranker) {
        (None, None) => "found by words and by meaning, ordered by the local reranker".to_string(),
        (Some(reason), None) => {
            format!("found by words only ({reason}), ordered by the local reranker")
        }
        (Some(meaning), Some(reranker)) if meaning == reranker => {
            format!("found and ordered by word matches only ({meaning})")
        }
        (Some(meaning), Some(reranker)) => {
            format!("found by words only ({meaning}), ordered by word matches only ({reranker})")
        }
        (None, Some(reason)) => {
            format!("found by words and by meaning, ordered by word and meaning matches ({reason})")
        }
    };
    let mut output = format!(
        "Passages for “{question}”, {ranking}, copied exactly from the library; table captions \
         and text continued across pages are included as context.\n"
    );
    let mut left_out = 0;
    for passage in &passages {
        let location = match passage.kind {
            SourceKind::Pdf => format!("page {}", passage.page),
            SourceKind::Markdown => format!("section {}", passage.page),
        };
        let mut block = format!(
            "\n### {}\n{} — id `{}`, {location}\n",
            passage.citation(),
            passage.title,
            passage.key
        );
        for paragraph in &passage.paragraphs {
            write!(block, "\n{paragraph}\n")?;
        }
        if output.len() + block.len() > MAX_EXTRACT_CHARACTERS {
            left_out += 1;
        } else {
            output.push_str(&block);
        }
    }
    if left_out > 0 {
        write!(
            output,
            "\n[{left_out} more passages left out for length; ask a narrower question]\n"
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

/// The indexes of the code libraries a reader may use, each with the least strict class of code
/// the reader may see in it.
pub type CodeIndexes<'a> = [(&'a CodeIndex, LicenseClass)];

/// Runs `refs_search` on the indexes of the code libraries: the pieces of code that match, one
/// numbered entry each, the best of all the libraries first. Code the reader may not see is
/// neither returned nor named.
pub fn refs_search(
    indexes: &CodeIndexes<'_>,
    query: &str,
    entry: Option<String>,
    limit: Option<u32>,
) -> Result<String> {
    let limit = limit
        .unwrap_or(DEFAULT_REFS_RESULTS)
        .clamp(1, MAX_REFS_RESULTS);
    let limit = usize::try_from(limit).unwrap_or(usize::MAX);
    let search = |any_word: bool| -> Result<Vec<_>> {
        let mut hits = Vec::new();
        for (index, max_class) in indexes {
            hits.extend(index.search(&CodeQuery {
                text: query.to_string(),
                entry: entry.clone(),
                max_class: *max_class,
                limit,
                any_word,
            })?);
        }
        // Each index ranks its own hits; the exact names and then the bm25 ranks order them all.
        hits.sort_by(|a, b| b.exact.cmp(&a.exact).then(a.rank.total_cmp(&b.rank)));
        hits.truncate(limit);
        Ok(hits)
    };
    let mut hits = search(false)?;
    let mut output = String::new();
    // A description of what the code does rarely has all its words in one piece: then the pieces
    // with some of them, the best first.
    if hits.is_empty() {
        hits = search(true)?;
        if hits.is_empty() {
            return Ok(format!("No code for “{query}”."));
        }
        writeln!(
            output,
            "No piece has all the words of “{query}”; these have some of them, the best first."
        )?;
    }
    for (number, hit) in (1..).zip(&hits) {
        let piece = match &hit.name {
            Some(name) => format!("{} `{name}`", hit.kind),
            None => format!("lines {}–{}", hit.start_line, hit.end_line),
        };
        writeln!(
            output,
            "{number}. `{}`\n   {piece} — {}, entry `{}`, {} code\n   {}",
            hit.citation(),
            hit.project,
            hit.entry,
            hit.class.as_str(),
            plain_snippet(&hit.snippet)
        )?;
    }
    Ok(output)
}

/// Runs `refs_read` on the indexes of the code libraries: the citation, where the lines are and
/// the code with line numbers. A file the reader may not see is reported like one that is not in
/// the library.
pub fn refs_read(
    indexes: &CodeIndexes<'_>,
    entry: &str,
    path: &str,
    start: u32,
    end: Option<u32>,
) -> Result<String> {
    let mut excerpt = None;
    for (index, max_class) in indexes {
        excerpt = index.read(entry, path, start, end, *max_class)?;
        if excerpt.is_some() {
            break;
        }
    }
    let excerpt =
        excerpt.ok_or_else(|| anyhow!("`{path}` of `{entry}` is not in the code library"))?;
    if excerpt.lines == 0 {
        return Ok(format!("`{path}` of `{entry}` is empty."));
    }
    let mut output = format!(
        "`{}`\n{}, {} code; lines {}–{} of {}",
        excerpt.citation(),
        excerpt.project,
        excerpt.class.as_str(),
        excerpt.start_line,
        excerpt.end_line,
        excerpt.lines
    );
    if let Some((kind, name, first, last)) = &excerpt.enclosing {
        let name = name
            .as_deref()
            .map_or_else(String::new, |name| format!(" `{name}`"));
        write!(output, ", in {kind}{name} (lines {first}–{last})")?;
    }
    output.push_str("\n\n");
    let width = excerpt.end_line.to_string().len();
    for (number, line) in (excerpt.start_line..).zip(excerpt.text.lines()) {
        writeln!(output, "{number:>width$} | {line}")?;
    }
    if excerpt.end_line < excerpt.lines {
        let more = (excerpt.lines - excerpt.end_line).min(MAX_READ_LINES);
        write!(
            output,
            "\n[continues: read from line {} for up to {more} more lines]\n",
            excerpt.end_line + 1
        )?;
    }
    Ok(output)
}

/// Reads the files of a `refs_compare`, relative to `base` unless absolute: each with the path
/// given, for the report, and its text.
pub fn read_compared_files(
    paths: &[String],
    base: Option<&std::path::Path>,
) -> Result<Vec<(String, String)>> {
    if paths.is_empty() {
        return Err(anyhow!("name at least one file to compare"));
    }
    if paths.len() > MAX_COMPARED_FILES {
        return Err(anyhow!(
            "at most {MAX_COMPARED_FILES} files at a time, {} were given",
            paths.len()
        ));
    }
    paths
        .iter()
        .map(|path| {
            let given = std::path::Path::new(path);
            let full = match base {
                Some(base) if given.is_relative() => base.join(given),
                _ => given.to_path_buf(),
            };
            let size = std::fs::metadata(&full)
                .map_err(|error| anyhow!("`{path}`: {error}"))?
                .len();
            if size > MAX_COMPARED_BYTES {
                return Err(anyhow!("`{path}` is larger than 1 MiB"));
            }
            let text = std::fs::read_to_string(&full)
                .map_err(|error| anyhow!("`{path}` cannot be read as text: {error}"))?;
            Ok((path.clone(), text))
        })
        .collect()
}

/// Runs `refs_compare`: the files of the project in `candidates` against the code of `indexes`
/// that the reader may see, limited to `entries` if given. The report names the references only
/// by citation, so that it carries none of their text.
/// The most matches `refs_compare` lists for each file, the strongest first.
const MAX_COMPARED_MATCHES: usize = 12;
/// The most entries it names for each file.
const MAX_COMPARED_ENTRIES: usize = 5;

pub fn refs_compare(
    indexes: &CodeIndexes<'_>,
    candidates: &[(String, String)],
    entries: Option<Vec<String>>,
) -> Result<String> {
    let mut references: Vec<IndexedCodeFile> = Vec::new();
    for (index, max_class) in indexes {
        references.extend(index.files(entries.as_deref(), *max_class)?);
    }
    if references.is_empty() {
        return Ok("No reference code to compare with: no entry of the code library that you may read matches.".to_string());
    }
    let compared: Vec<ComparedFile<'_>> = candidates
        .iter()
        .map(|(path, text)| ComparedFile {
            id: path,
            text,
            prose: is_prose(path),
        })
        .collect();
    let reference_files: Vec<ComparedFile<'_>> = references
        .iter()
        .map(|file| ComparedFile {
            id: &file.path,
            text: &file.content,
            prose: false,
        })
        .collect();
    let comparison = contamination::compare(&compared, &reference_files);
    let cite = |reference: usize, lines: (u32, u32)| {
        let file = &references[reference];
        code_citation(&file.entry, &file.commit, &file.path, lines.0, lines.1)
    };

    let entry_count = {
        let mut names: Vec<&str> = references.iter().map(|file| file.entry.as_str()).collect();
        names.dedup();
        names.len()
    };
    let mut output = format!(
        "Contamination check of {} files against {} files of {entry_count} entries of the code library.\nA clean result does not prove that nothing was copied, and each match needs a person's judgement.\n",
        candidates.len(),
        references.len(),
    );
    for (number, (path, text)) in candidates.iter().enumerate() {
        let specification = is_prose(path)
            .then(|| specification_problems(text))
            .flatten();
        let heading = if specification.is_some() {
            format!("\n## `{path}` (specification)\n")
        } else {
            format!("\n## `{path}`\n")
        };
        output.push_str(&heading);
        for problem in specification.iter().flatten() {
            writeln!(output, "- {problem}")?;
        }
        let mut matches: Vec<_> = comparison
            .matches
            .iter()
            .filter(|found| found.candidate == number)
            .collect();
        if matches.is_empty() {
            output.push_str("- no shared text found\n");
            continue;
        }
        // Which entries it resembles, the most fingerprints first.
        let mut by_entry: Vec<(&str, usize, usize)> = Vec::new();
        for found in &matches {
            let entry = references[found.reference].entry.as_str();
            match by_entry.iter_mut().find(|(name, _, _)| *name == entry) {
                Some((_, count, fingerprints)) => {
                    *count += 1;
                    *fingerprints += found.fingerprints;
                }
                None => by_entry.push((entry, 1, found.fingerprints)),
            }
        }
        by_entry.sort_by(|a, b| b.2.cmp(&a.2).then(a.0.cmp(b.0)));
        let listed: Vec<String> = by_entry
            .iter()
            .take(MAX_COMPARED_ENTRIES)
            .map(|(entry, count, fingerprints)| {
                format!("`{entry}` ({count} matches, {fingerprints} fingerprints)")
            })
            .collect();
        let others = by_entry.len().saturating_sub(MAX_COMPARED_ENTRIES);
        writeln!(
            output,
            "- entries: {}{}",
            listed.join(", "),
            if others > 0 {
                format!(" and {others} more")
            } else {
                String::new()
            }
        )?;
        // Verbatim first, then renamed and comments; within each, the strongest first.
        matches.sort_by(|a, b| {
            a.kind
                .cmp(&b.kind)
                .then(b.fingerprints.cmp(&a.fingerprints))
                .then(a.candidate_lines.cmp(&b.candidate_lines))
        });
        let hidden = matches.len().saturating_sub(MAX_COMPARED_MATCHES);
        for found in matches.into_iter().take(MAX_COMPARED_MATCHES) {
            writeln!(
                output,
                "- {}, lines {}–{} ↔ `{}` ({} fingerprints)",
                found.kind.as_str(),
                found.candidate_lines.0,
                found.candidate_lines.1,
                cite(found.reference, found.reference_lines),
                found.fingerprints
            )?;
        }
        if hidden > 0 {
            writeln!(
                output,
                "- and {hidden} weaker matches: give `entries` to see those of some entries"
            )?;
        }
    }
    if !comparison.shared_names.is_empty() {
        output.push_str("\n## Rare names shared with the reference\n");
        for (name, files) in &comparison.shared_names {
            let places: Vec<String> = files
                .iter()
                .map(|&file| {
                    let file = &references[file];
                    format!("`{}@{}:{}`", file.entry, file.commit, file.path)
                })
                .collect();
            writeln!(output, "- `{name}`: {}", places.join(", "))?;
        }
    }
    Ok(output)
}

fn is_prose(path: &str) -> bool {
    path.ends_with(".md")
}

/// What is wrong with a specification of a clean room: a Markdown document whose YAML header
/// has `kind: specification`. `None` if the document is not one.
fn specification_problems(text: &str) -> Option<Vec<String>> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let rest = text
        .strip_prefix("---\n")
        .or_else(|| text.strip_prefix("---\r\n"))?;
    let header: Vec<&str> = rest
        .lines()
        .take_while(|line| line.trim_end() != "---")
        .collect();
    let field = |name: &str| {
        header
            .iter()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':').map(str::trim))
    };
    if field("kind") != Some("specification") {
        return None;
    }
    let mut problems = Vec::new();
    match field("sources") {
        None => problems
            .push("the header has no `sources`: list the entries read, as `id@commit`".to_string()),
        Some("[]") => {
            problems.push("`sources` is empty: list the entries read, as `id@commit`".to_string())
        }
        Some(_) => {}
    }
    match field("review") {
        None => problems.push("the header has no `review`: it is not reviewed".to_string()),
        Some(review) if review != "approved" => problems.push(format!(
            "`review` is `{review}`: only an approved specification passes to the implementer"
        )),
        Some(_) => {}
    }
    let fences: Vec<String> = (1..)
        .zip(text.lines())
        .filter(|(_, line)| {
            line.trim_start().starts_with("```") || line.trim_start().starts_with("~~~")
        })
        .map(|(line, _)| line.to_string())
        .step_by(2)
        .collect();
    if !fences.is_empty() {
        problems.push(format!(
            "code blocks start at lines {}: a specification describes behaviour and holds no code",
            fences.join(", ")
        ));
    }
    Some(problems)
}

/// The languages a page of the library can be translated into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    German,
    French,
    Spanish,
    Italian,
}

impl Language {
    pub const ALL: [Language; 5] = [
        Language::English,
        Language::German,
        Language::French,
        Language::Spanish,
        Language::Italian,
    ];

    /// The name of the language in English, as the agents read it.
    pub fn name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::German => "German",
            Language::French => "French",
            Language::Spanish => "Spanish",
            Language::Italian => "Italian",
        }
    }

    /// The name of the language in the language itself, as the menu shows it.
    pub fn native_name(self) -> &'static str {
        match self {
            Language::English => "English",
            Language::German => "Deutsch",
            Language::French => "Français",
            Language::Spanish => "Español",
            Language::Italian => "Italiano",
        }
    }
}

/// How a translation keeps the original authoritative; the agent prompt states the same rules
/// for answers in another language.
const TRANSLATION_RULES: &str = "\
- Keep the original text exactly as it is and give the translation next to it, paragraph by \
paragraph; the translation is for understanding, the original is authoritative.
- In tables keep every original column and add one with the translated descriptions.
- Never translate names of registers, fields, bits, instructions, commands, values, offsets and \
units; keep normative words (MUST, SHOULD, MAY, reserved) in English with the translation in \
parentheses.
- Mark the translation as a translation, and keep the citation.";

/// The request to an agent to translate a page of the library into `language`: the rules, then
/// the page as `docs_read_page` returns it.
pub fn translation_request(
    index: &Index,
    id: &str,
    page: u32,
    language: Language,
) -> Result<String> {
    let page_text = read_page(index, id, page)?;
    Ok(format!(
        "Translate this page of the documentation library into {}.\n{TRANSLATION_RULES}\n\n{page_text}",
        language.name()
    ))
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
