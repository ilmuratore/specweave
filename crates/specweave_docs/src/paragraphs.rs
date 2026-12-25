//! Rebuilds paragraphs from the positions of the text on PDF pages. PDFium returns the text of
//! a page line by line, with no paragraph boundaries and with table rows split over several
//! lines; the positions recover both.

use std::collections::HashMap;

use crate::index::section_number;

/// A run of text on a page, in PDF coordinates (points, y grows upwards).
#[derive(Clone, Debug, PartialEq)]
pub struct TextRun {
    pub left: f32,
    pub right: f32,
    pub top: f32,
    pub bottom: f32,
    pub text: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct PageLayout {
    pub height: f32,
    pub runs: Vec<TextRun>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParagraphKind {
    /// A numbered section title, such as "12.11.1 Microcode Update".
    Heading,
    /// The title of a table or figure, such as "Table 12-7. Microcode Update Field Definitions".
    Caption,
    /// Prose, a list item or a table row.
    Text,
}

impl ParagraphKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ParagraphKind::Heading => "heading",
            ParagraphKind::Caption => "caption",
            ParagraphKind::Text => "text",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paragraph {
    pub kind: ParagraphKind,
    pub text: String,
    /// The last paragraph of a page that does not end its sentence: it goes on at the top of
    /// the next page.
    pub continues: bool,
}

/// PDFium returns this character in place of a hyphen that breaks a word at the end of a line,
/// with no line break after it; a run that ends with it goes on with the rest of the word.
pub const BROKEN_WORD: char = '\u{2}';

/// Running headers and footers sit in these bands at the top and bottom of the page.
const MARGIN_BAND: f32 = 0.08;
/// A margin line repeated on this many pages of a document, digits aside, is a running header
/// or footer; chapter headers repeat only within their chapter.
const REPEATED_PAGES: usize = 3;
/// A vertical step this much larger than the usual line pitch separates two paragraphs.
const PARAGRAPH_GAP: f32 = 1.35;
/// Horizontal tolerance, in points, when comparing where lines start.
const INDENT_TOLERANCE: f32 = 3.;
/// Dots in a row, spaces aside, that make a dot leader of a table of contents.
const CONTENTS_LEADER_DOTS: usize = 8;
const BULLETS: [char; 4] = ['•', '–', '—', '■'];

/// The paragraphs of every page of a document.
pub fn document_paragraphs(pages: &[PageLayout]) -> Vec<Vec<Paragraph>> {
    let lines: Vec<Vec<Line>> = pages.iter().map(page_lines).collect();
    let repeated = repeated_margin_lines(pages, &lines);
    pages
        .iter()
        .zip(lines)
        .map(|(page, lines)| {
            let body: Vec<Line> = lines
                .into_iter()
                .filter(|line| {
                    !(in_margin(line, page.height)
                        && repeated.contains_key(&margin_key(&line.text)))
                })
                .collect();
            page_paragraphs(&body)
        })
        .collect()
}

#[derive(Clone, Debug)]
struct Line {
    left: f32,
    top: f32,
    bottom: f32,
    text: String,
}

/// Joins the runs of a page that follow each other on the same line, such as the cells of a
/// table row, keeping the reading order of the runs.
fn page_lines(page: &PageLayout) -> Vec<Line> {
    let mut lines: Vec<Line> = Vec::new();
    let mut last_right = f32::NEG_INFINITY;
    for run in &page.runs {
        let text = collapse_whitespace(&run.text);
        if text.is_empty() {
            continue;
        }
        let height = (run.top - run.bottom).max(1.);
        let same_line = lines.last().is_some_and(|line| {
            (line.top - run.top).abs() <= height * 0.5 && run.left >= last_right - INDENT_TOLERANCE
        });
        match lines.last_mut() {
            Some(line) if same_line => {
                line.top = line.top.max(run.top);
                line.bottom = line.bottom.min(run.bottom);
                line.text.push(' ');
                line.text.push_str(&text);
            }
            _ => lines.push(Line {
                left: run.left,
                top: run.top,
                bottom: run.bottom,
                text,
            }),
        }
        last_right = run.right;
    }
    lines
}

fn in_margin(line: &Line, page_height: f32) -> bool {
    line.bottom > page_height * (1. - MARGIN_BAND) || line.top < page_height * MARGIN_BAND
}

/// The text of a margin line without digits, so that page numbers do not hide repetition.
fn margin_key(text: &str) -> String {
    collapse_whitespace(&text.replace(|character: char| character.is_ascii_digit(), ""))
}

fn repeated_margin_lines(pages: &[PageLayout], lines: &[Vec<Line>]) -> HashMap<String, usize> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for (page, lines) in pages.iter().zip(lines) {
        let mut keys: Vec<String> = lines
            .iter()
            .filter(|line| in_margin(line, page.height))
            .map(|line| margin_key(&line.text))
            .filter(|key| !key.is_empty())
            .collect();
        keys.sort();
        keys.dedup();
        for key in keys {
            *counts.entry(key).or_default() += 1;
        }
    }
    let threshold = REPEATED_PAGES.min(pages.len()).max(2);
    counts.retain(|_, count| *count >= threshold);
    counts
}

fn page_paragraphs(lines: &[Line]) -> Vec<Paragraph> {
    let pitch = line_pitch(lines);
    let mut paragraphs: Vec<Paragraph> = Vec::new();
    let mut previous: Option<&Line> = None;
    let mut lines_in_paragraph = 0;
    let mut first_left = 0.;
    for line in lines {
        // Going up the page means a new column.
        let spaced_above = previous.is_none_or(|previous| {
            let step = previous.top - line.top;
            step < 0. || step > pitch * PARAGRAPH_GAP
        });
        let kind = line_kind(&line.text, spaced_above);
        let (starts_paragraph, next_in_cell) = match (previous, paragraphs.last()) {
            (Some(previous), Some(last)) => {
                let new_kind = kind != ParagraphKind::Text || last.kind != ParagraphKind::Text;
                let bullet = line.text.starts_with(BULLETS);
                // A line left of the one above starts a new table row; after the first
                // line of a paragraph it is the end of a first-line indent instead.
                let new_row =
                    lines_in_paragraph > 1 && line.left < previous.left - INDENT_TOLERANCE;
                // A paragraph that starts in the column where the lines above went on, right
                // of where they started, is the next paragraph of the same table cell.
                let next_in_cell = spaced_above
                    && lines_in_paragraph > 1
                    && line.left > first_left + INDENT_TOLERANCE
                    && (line.left - previous.left).abs() <= INDENT_TOLERANCE
                    && !(new_kind || bullet || new_row);
                let starts = new_kind || bullet || new_row || (spaced_above && !next_in_cell);
                (starts, next_in_cell)
            }
            _ => (true, false),
        };
        if starts_paragraph {
            paragraphs.push(Paragraph {
                kind,
                text: line.text.clone(),
                continues: false,
            });
            lines_in_paragraph = 1;
            first_left = line.left;
        } else if let Some(last) = paragraphs.last_mut() {
            if next_in_cell {
                last.text.push('\n');
                last.text.push_str(&line.text);
            } else {
                join_line(&mut last.text, &line.text);
            }
            lines_in_paragraph += 1;
        }
        previous = Some(line);
    }
    // Entries of tables of contents and lists of figures point to pages and hold nothing to
    // extract.
    paragraphs.retain(|paragraph| !is_contents_entry(&paragraph.text));
    for paragraph in &mut paragraphs {
        // A broken word that no line completes on this page goes on on the next one.
        if paragraph.text.contains(BROKEN_WORD) {
            paragraph.text = paragraph.text.replace(BROKEN_WORD, "-");
        }
    }
    if let Some(last) = paragraphs.last_mut() {
        last.continues = last.kind == ParagraphKind::Text
            && !last.text.ends_with(['.', ':', ';', '!', '?', ')']);
    }
    paragraphs
}

/// The vertical step between consecutive lines of a paragraph: the smallest step between
/// lines at least one line height apart. Paragraphs and table rows are further apart, and
/// closer lines overlap, such as the labels of a figure. A page full of one-line table rows
/// has few line steps, so a typical step would be the row gap.
fn line_pitch(lines: &[Line]) -> f32 {
    let mut heights: Vec<f32> = lines.iter().map(|line| line.top - line.bottom).collect();
    heights.sort_by(f32::total_cmp);
    let line_height = heights.get(heights.len() / 2).copied().unwrap_or_default();
    lines
        .windows(2)
        .map(|pair| pair[0].top - pair[1].top)
        .filter(|step| *step >= line_height && *step > 0.)
        .min_by(f32::total_cmp)
        .unwrap_or(f32::INFINITY)
}

/// The kind of paragraph a line starts. A heading needs space above it, a numbered section
/// with at least two parts ("12.11.1", "A.1") and a capital letter after the number, so that
/// bit numbers in figures ("63 1 0") and wrapped prose ("1.5 V supply") stay text.
fn line_kind(text: &str, spaced_above: bool) -> ParagraphKind {
    let mut words = text.split_whitespace();
    let first = words.next().unwrap_or_default();
    let label = words.next().unwrap_or_default();
    let numbered_label = label.ends_with('.')
        && label
            .trim_end_matches('.')
            .contains(|character: char| character.is_ascii_digit());
    if (first == "Table" || first == "Figure") && numbered_label {
        return ParagraphKind::Caption;
    }
    let heading = spaced_above
        && text.len() <= 120
        && !text.ends_with('.')
        && section_number(text).is_some_and(|number| number.contains('.'))
        && label.starts_with(|character: char| character.is_uppercase());
    if heading {
        ParagraphKind::Heading
    } else {
        ParagraphKind::Text
    }
}

/// Joins a line to the paragraph above it: a word that PDFium marks as broken at the end of
/// the line is joined back without its hyphen, and one broken by a printed hyphen keeps it;
/// other lines are joined with a space.
fn join_line(paragraph: &mut String, line: &str) {
    if paragraph.ends_with(BROKEN_WORD) {
        paragraph.pop();
    } else {
        let printed_hyphen = paragraph.ends_with('-')
            && paragraph
                .chars()
                .rev()
                .nth(1)
                .is_some_and(char::is_alphanumeric);
        if !printed_hyphen {
            paragraph.push(' ');
        }
    }
    paragraph.push_str(line);
}

/// A line of a table of contents: a dot leader towards a page number, such as
/// "Figure 17-9. CPPC_ENABLE . . . . . 704".
fn is_contents_entry(text: &str) -> bool {
    let mut dots = 0;
    for character in text.chars().filter(|character| !character.is_whitespace()) {
        dots = if character == '.' { dots + 1 } else { 0 };
        if dots >= CONTENTS_LEADER_DOTS {
            return true;
        }
    }
    false
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    fn run(left: f32, top: f32, text: &str) -> TextRun {
        TextRun {
            left,
            right: left + text.len() as f32 * 4.,
            top,
            bottom: top - 8.,
            text: text.into(),
        }
    }

    fn texts(paragraphs: &[Paragraph]) -> Vec<(ParagraphKind, &str, bool)> {
        paragraphs
            .iter()
            .map(|paragraph| (paragraph.kind, paragraph.text.as_str(), paragraph.continues))
            .collect()
    }

    /// The layout of SDM vol. 3A p. 401: table rows start at the left column and go on in the
    /// description column, where a cell can hold a second paragraph; the cells of a row can be
    /// separate runs; a hyphen breaks a word over two lines.
    fn table_page(page_number: &str) -> PageLayout {
        PageLayout {
            height: 792.,
            runs: vec![
                run(507., 760., &format!("Vol. 3A {page_number}")),
                run(50., 700., "12.11.1 Microcode Update"),
                run(50., 680., "Table 12-7. Microcode Update Field Definitions"),
                run(50., 660., "Processor Signature 12 4 "),
                run(290., 660., "Extended family, extended "),
                run(396., 660., "model"),
                run(290., 649., "of processor that requires this update."),
                run(290., 638., "Each update is designed for one processor."),
                run(290., 612., "Software should check the signature."),
                run(
                    50.,
                    596.,
                    "Checksum 16 4 Checksum of Update Data and Header. Used to verify",
                ),
                run(290., 585., "the integrity of the update."),
                run(50., 569., "Processor Flags 24 4 Platform type in this 4-"),
                run(290., 558., "byte field. Each bit represents a platform"),
                run(50., 40., &format!("Page {page_number} of the manual")),
            ],
        }
    }

    #[test]
    fn table_rows_become_whole_paragraphs() {
        let pages = document_paragraphs(&[table_page("12-29"), table_page("12-30")]);
        assert_eq!(
            texts(&pages[0]),
            vec![
                (ParagraphKind::Heading, "12.11.1 Microcode Update", false),
                (
                    ParagraphKind::Caption,
                    "Table 12-7. Microcode Update Field Definitions",
                    false
                ),
                (
                    ParagraphKind::Text,
                    "Processor Signature 12 4 Extended family, extended model of processor that requires this update. Each update is designed for one processor.\nSoftware should check the signature.",
                    false
                ),
                (
                    ParagraphKind::Text,
                    "Checksum 16 4 Checksum of Update Data and Header. Used to verify the integrity of the update.",
                    false
                ),
                (
                    ParagraphKind::Text,
                    "Processor Flags 24 4 Platform type in this 4-byte field. Each bit represents a platform",
                    true
                ),
            ]
        );
    }

    #[test]
    fn prose_paragraphs_are_split_at_wider_gaps_and_bullets() {
        let page = PageLayout {
            height: 792.,
            runs: vec![
                run(50., 700., "Software may enable CPPC by setting"),
                run(50., 689., "the enable bit. It is set once."),
                run(50., 664., "When CPPC is enabled, the hardware"),
                run(50., 653., "computes the capabilities."),
                run(50., 642., "• CPPC_En (CPPC Enable)—Bit 0."),
            ],
        };
        assert_eq!(
            texts(&document_paragraphs(&[page])[0]),
            vec![
                (
                    ParagraphKind::Text,
                    "Software may enable CPPC by setting the enable bit. It is set once.",
                    false
                ),
                (
                    ParagraphKind::Text,
                    "When CPPC is enabled, the hardware computes the capabilities.",
                    false
                ),
                (ParagraphKind::Text, "• CPPC_En (CPPC Enable)—Bit 0.", false),
            ]
        );
    }

    #[test]
    fn numbers_without_a_title_are_not_headings() {
        let page = PageLayout {
            height: 792.,
            runs: vec![
                run(50., 700., "The register layout is shown below."),
                run(50., 670., "63 1 0"),
                run(50., 640., "It uses a 1.5 V supply and a"),
                run(50., 629., "1.5 V Reference for the clock."),
                run(60., 600., "First-line indent of a paragraph"),
                run(50., 589., "that goes on here."),
            ],
        };
        assert_eq!(
            texts(&document_paragraphs(&[page])[0]),
            vec![
                (
                    ParagraphKind::Text,
                    "The register layout is shown below.",
                    false
                ),
                (ParagraphKind::Text, "63 1 0", false),
                (
                    ParagraphKind::Text,
                    "It uses a 1.5 V supply and a 1.5 V Reference for the clock.",
                    false
                ),
                (
                    ParagraphKind::Text,
                    "First-line indent of a paragraph that goes on here.",
                    false
                ),
            ]
        );
    }

    #[test]
    fn words_broken_by_pdfium_are_joined() {
        let page = PageLayout {
            height: 792.,
            runs: vec![
                run(50., 700., "the size of the micro\u{2}"),
                run(50., 689., "code update is a 4-"),
                run(50., 678., "byte value."),
                run(50., 650., "It goes on in the next \u{2}"),
            ],
        };
        assert_eq!(
            texts(&document_paragraphs(&[page])[0]),
            vec![
                (
                    ParagraphKind::Text,
                    "the size of the microcode update is a 4-byte value.",
                    false
                ),
                (ParagraphKind::Text, "It goes on in the next -", true),
            ]
        );
    }

    #[test]
    fn contents_entries_are_left_out() {
        let page = PageLayout {
            height: 792.,
            runs: vec![
                run(
                    50.,
                    700.,
                    "Figure 17-9. CPPC_ENABLE . . . . . . . . . . . . . 704",
                ),
                run(
                    50.,
                    670.,
                    "17.6.3.1 CPPC_ENABLE .............................. 704",
                ),
                run(50., 650., "The value is 1... or 0."),
            ],
        };
        assert_eq!(
            texts(&document_paragraphs(&[page])[0]),
            vec![(ParagraphKind::Text, "The value is 1... or 0.", false)]
        );
    }

    #[test]
    fn margin_lines_stay_unless_repeated() {
        let page = table_page("12-29");
        let single = document_paragraphs(std::slice::from_ref(&page));
        assert_eq!(single[0][0].text, "Vol. 3A 12-29");
        assert_eq!(
            single[0].last().map(|paragraph| paragraph.text.as_str()),
            Some("Page 12-29 of the manual")
        );
    }
}
