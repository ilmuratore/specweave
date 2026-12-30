//! The contamination check of a clean room: where new code, or a specification, shares text with
//! the reference code. It finds three kinds of match:
//!
//! - **verbatim**: the same run of tokens, names included;
//! - **renamed**: the same run of tokens once names, numbers and strings are replaced by
//!   placeholders, as when code is copied and its names changed;
//! - **comment**: the same run of words in comments, or in the prose of a document.
//!
//! Runs are compared by winnowing (Schleimer, Wilkerson and Aiken, 2003, the method of MOSS):
//! each file is reduced to the hashes of its runs of `k` tokens, and only the smallest hash in
//! every window of `w` of them is kept, so that any shared run of at least `k + w - 1` tokens is
//! found. The report says where to look; a clean report does not prove that nothing was copied,
//! and a match is for a person to judge (a register layout taken from a manual matches too).

use std::collections::{HashMap, HashSet};

/// Tokens in a run of code compared at once.
const CODE_K: usize = 24;
/// Words in a run of comment or prose compared at once.
const TEXT_K: usize = 10;
/// Consecutive runs among which one fingerprint is kept.
const WINDOW: usize = 8;
/// Fingerprints of two matches closer than this, in tokens, belong to one region.
const MERGE_GAP: usize = CODE_K;
/// A run of code with fewer different tokens than this is repetitive (a table of constants, a
/// list, padding): it matches every other table and says nothing about copying, so it gives no
/// fingerprint.
const MIN_DISTINCT_CODE: usize = 8;
const MIN_DISTINCT_WORDS: usize = 5;
/// A renamed region with fewer fingerprints than this is a common shape of code (the head of a
/// table, a short loop), not a copy: a renamed function of a dozen lines has about twenty.
const MIN_RENAMED_FINGERPRINTS: usize = 6;

/// What a reported region shares with the reference.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MatchKind {
    Verbatim,
    Renamed,
    Comment,
}

impl MatchKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MatchKind::Verbatim => "verbatim",
            MatchKind::Renamed => "renamed",
            MatchKind::Comment => "comment",
        }
    }
}

/// A file to compare: an id for the report, and its text.
pub struct ComparedFile<'a> {
    pub id: &'a str,
    pub text: &'a str,
    /// Whether the text is prose (a Markdown document) rather than code: only its words are
    /// compared.
    pub prose: bool,
}

/// A region of a candidate file that shares text with a region of a reference file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Match {
    pub kind: MatchKind,
    /// Index of the candidate in the list given to [`compare`].
    pub candidate: usize,
    pub candidate_lines: (u32, u32),
    /// Index of the reference in the list given to [`compare`].
    pub reference: usize,
    pub reference_lines: (u32, u32),
    /// Fingerprints shared in the region: the more, the longer the shared text.
    pub fingerprints: usize,
}

/// Names longer than [`RARE_NAME_LENGTH`] that a candidate shares with at most
/// [`RARE_NAME_FILES`] reference files: a name invented by the reference that reappears is worth
/// a look, even where the code around it differs.
pub const RARE_NAME_LENGTH: usize = 12;
pub const RARE_NAME_FILES: usize = 2;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Comparison {
    /// The regions, by candidate, then kind (verbatim first), then position.
    pub matches: Vec<Match>,
    /// Rare names shared with the reference, sorted, with the references they appear in.
    pub shared_names: Vec<(String, Vec<usize>)>,
}

/// Compares every candidate with every reference.
pub fn compare(candidates: &[ComparedFile<'_>], references: &[ComparedFile<'_>]) -> Comparison {
    let reference_texts: Vec<Tokens> = references.iter().map(tokens_of).collect();
    let mut verbatim = FingerprintIndex::default();
    let mut renamed = FingerprintIndex::default();
    let mut words = FingerprintIndex::default();
    let mut name_files: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, tokens) in reference_texts.iter().enumerate() {
        verbatim.add(
            index,
            &fingerprints(&tokens.code, CODE_K, MIN_DISTINCT_CODE, |token| &token.text),
        );
        renamed.add(
            index,
            &fingerprints(&tokens.code, CODE_K, MIN_DISTINCT_CODE, |token| {
                &token.shape
            }),
        );
        words.add(
            index,
            &fingerprints(&tokens.words, TEXT_K, MIN_DISTINCT_WORDS, |token| {
                &token.text
            }),
        );
        let names: HashSet<&str> = tokens.names().collect();
        for name in names {
            name_files.entry(name).or_default().push(index);
        }
    }

    let mut comparison = Comparison::default();
    let mut shared: HashMap<String, Vec<usize>> = HashMap::new();
    for (candidate, file) in candidates.iter().enumerate() {
        let tokens = tokens_of(file);
        let mut found = Vec::new();
        let verbatim_matches = verbatim.matches(&fingerprints(
            &tokens.code,
            CODE_K,
            MIN_DISTINCT_CODE,
            |token| &token.text,
        ));
        found.extend(regions(
            MatchKind::Verbatim,
            candidate,
            &verbatim_matches,
            &tokens.code,
            &reference_texts,
            |reference| &reference.code,
        ));
        // A verbatim run also matches as renamed: only renamed regions that no verbatim region
        // of the same reference overlaps are reported.
        let renamed_regions = regions(
            MatchKind::Renamed,
            candidate,
            &renamed.matches(&fingerprints(
                &tokens.code,
                CODE_K,
                MIN_DISTINCT_CODE,
                |token| &token.shape,
            )),
            &tokens.code,
            &reference_texts,
            |reference| &reference.code,
        );
        let overlaps_verbatim = |region: &Match| {
            found.iter().any(|verbatim: &Match| {
                verbatim.reference == region.reference
                    && verbatim.candidate_lines.0 <= region.candidate_lines.1
                    && region.candidate_lines.0 <= verbatim.candidate_lines.1
            })
        };
        let renamed_regions: Vec<Match> = renamed_regions
            .into_iter()
            .filter(|region| !overlaps_verbatim(region))
            .collect();
        found.extend(renamed_regions);
        found.extend(regions(
            MatchKind::Comment,
            candidate,
            &words.matches(&fingerprints(
                &tokens.words,
                TEXT_K,
                MIN_DISTINCT_WORDS,
                |token| &token.text,
            )),
            &tokens.words,
            &reference_texts,
            |reference| &reference.words,
        ));
        found.sort_by_key(|found| (found.kind, found.candidate_lines, found.reference));
        comparison.matches.extend(found);

        for name in tokens.names() {
            if let Some(files) = name_files.get(name)
                && files.len() <= RARE_NAME_FILES
            {
                shared
                    .entry(name.to_string())
                    .or_insert_with(|| files.clone());
            }
        }
    }
    let mut shared: Vec<_> = shared.into_iter().collect();
    shared.sort();
    comparison.shared_names = shared;
    comparison
}

/// A token of code, or a word of a comment or of prose, with its line.
struct Token {
    /// The token as written, or the word in lower case.
    text: String,
    /// The token with names, numbers and strings replaced by placeholders.
    shape: String,
    line: u32,
    is_name: bool,
}

struct Tokens {
    code: Vec<Token>,
    words: Vec<Token>,
}

impl Tokens {
    fn names(&self) -> impl Iterator<Item = &str> {
        self.code
            .iter()
            .filter(|token| token.is_name && token.text.len() > RARE_NAME_LENGTH)
            .map(|token| token.text.as_str())
    }
}

/// Keywords keep their text in the shape of the code: they are its structure, not its names.
const KEYWORDS: &[&str] = &[
    "as", "break", "case", "char", "const", "continue", "crate", "default", "do", "double", "else",
    "enum", "extern", "false", "fn", "for", "goto", "if", "impl", "in", "int", "let", "long",
    "loop", "match", "mod", "mut", "pub", "return", "self", "short", "signed", "sizeof", "static",
    "struct", "switch", "trait", "true", "type", "typedef", "union", "unsafe", "unsigned", "use",
    "void", "volatile", "where", "while",
];

fn tokens_of(file: &ComparedFile<'_>) -> Tokens {
    let mut tokens = Tokens {
        code: Vec::new(),
        words: Vec::new(),
    };
    if file.prose {
        for (line, text) in (1..).zip(file.text.lines()) {
            push_words(text, line, &mut tokens.words);
        }
        return tokens;
    }
    let bytes = file.text.as_bytes();
    let mut line = 1u32;
    let mut index = 0;
    while index < bytes.len() {
        let byte = bytes[index];
        if byte == b'\n' {
            line += 1;
            index += 1;
        } else if byte.is_ascii_whitespace() {
            index += 1;
        } else if bytes[index..].starts_with(b"//") {
            let end = find(bytes, index, b"\n").unwrap_or(bytes.len());
            push_words(&file.text[index + 2..end], line, &mut tokens.words);
            index = end;
        } else if bytes[index..].starts_with(b"/*") {
            let end = find(bytes, index + 2, b"*/").map_or(bytes.len(), |end| end + 2);
            for (offset, text) in (0..).zip(file.text[index..end].lines()) {
                push_words(text, line + offset, &mut tokens.words);
            }
            line += u32::try_from(file.text[index..end].matches('\n').count()).unwrap_or(u32::MAX);
            index = end;
        } else if byte == b'"' || byte == b'\'' {
            let start = index;
            index += 1;
            while index < bytes.len() && bytes[index] != byte && bytes[index] != b'\n' {
                index += if bytes[index] == b'\\' { 2 } else { 1 };
            }
            index = (index + 1).min(bytes.len());
            // A `\\` before a character of more than one byte leaves the index inside it.
            while !file.text.is_char_boundary(index) {
                index += 1;
            }
            tokens.code.push(Token {
                text: file.text[start..index].to_string(),
                shape: "S".to_string(),
                line,
                is_name: false,
            });
        } else if byte.is_ascii_alphanumeric() || byte == b'_' {
            let start = index;
            while index < bytes.len()
                && (bytes[index].is_ascii_alphanumeric() || bytes[index] == b'_')
            {
                index += 1;
            }
            let text = &file.text[start..index];
            let (shape, is_name) = if byte.is_ascii_digit() {
                ("N", false)
            } else if KEYWORDS.contains(&text) {
                (text, false)
            } else {
                ("I", true)
            };
            tokens.code.push(Token {
                text: text.to_string(),
                shape: shape.to_string(),
                line,
                is_name,
            });
        } else {
            // One character of punctuation, or of text that is not ASCII.
            let length = file.text[index..].chars().next().map_or(1, char::len_utf8);
            let text = &file.text[index..index + length];
            tokens.code.push(Token {
                text: text.to_string(),
                shape: text.to_string(),
                line,
                is_name: false,
            });
            index += length;
        }
    }
    tokens
}

fn find(bytes: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    bytes[from..]
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|position| position + from)
}

fn push_words(text: &str, line: u32, out: &mut Vec<Token>) {
    for word in text
        .split(|character: char| !character.is_alphanumeric())
        .filter(|word| word.chars().count() > 1)
    {
        let word = word.to_lowercase();
        out.push(Token {
            shape: word.clone(),
            text: word,
            line,
            is_name: false,
        });
    }
}

/// The winnowed fingerprints of the runs of `k` tokens, each with the position of its run.
fn fingerprints(
    tokens: &[Token],
    k: usize,
    min_distinct: usize,
    part: impl Fn(&Token) -> &str,
) -> Vec<(u64, usize)> {
    if tokens.len() < k {
        return Vec::new();
    }
    let hashes: Vec<u64> = (0..=tokens.len() - k)
        .map(|start| {
            let run = &tokens[start..start + k];
            let distinct: HashSet<&str> = run.iter().map(&part).collect();
            if distinct.len() < min_distinct {
                return REPETITIVE;
            }
            // FNV-1a over the run, with a separator between tokens.
            let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
            for token in run {
                for byte in part(token).bytes().chain(std::iter::once(0)) {
                    hash ^= u64::from(byte);
                    hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
                }
            }
            // The largest value marks repetitive runs, which are never selected.
            hash.min(REPETITIVE - 1)
        })
        .collect();
    let mut selected: Vec<(u64, usize)> = Vec::new();
    let window = WINDOW.min(hashes.len());
    for start in 0..=hashes.len() - window {
        // The rightmost smallest hash of the window, kept once.
        let (offset, hash) = hashes[start..start + window]
            .iter()
            .enumerate()
            .rev()
            .min_by_key(|(_, hash)| **hash)
            .map(|(offset, hash)| (offset, *hash))
            .unwrap_or_default();
        let position = start + offset;
        if hash == REPETITIVE {
            continue;
        }
        if selected.last().is_none_or(|&(_, last)| last != position) {
            selected.push((hash, position));
        }
    }
    selected
}

/// The hash of a repetitive run: never a fingerprint.
const REPETITIVE: u64 = u64::MAX;

#[derive(Default)]
struct FingerprintIndex {
    by_hash: HashMap<u64, Vec<(usize, usize)>>,
}

impl FingerprintIndex {
    fn add(&mut self, reference: usize, fingerprints: &[(u64, usize)]) {
        for &(hash, position) in fingerprints {
            self.by_hash
                .entry(hash)
                .or_default()
                .push((reference, position));
        }
    }

    /// The fingerprints of a candidate found in the references: candidate position, reference
    /// and reference position.
    fn matches(&self, fingerprints: &[(u64, usize)]) -> Vec<(usize, usize, usize)> {
        let mut found = Vec::new();
        for &(hash, position) in fingerprints {
            for &(reference, reference_position) in self.by_hash.get(&hash).into_iter().flatten() {
                found.push((position, reference, reference_position));
            }
        }
        found
    }
}

/// The matches of one kind grouped in regions, one per stretch of a candidate that matches one
/// reference.
fn regions(
    kind: MatchKind,
    candidate: usize,
    matches: &[(usize, usize, usize)],
    candidate_tokens: &[Token],
    references: &[Tokens],
    reference_tokens: impl Fn(&Tokens) -> &Vec<Token>,
) -> Vec<Match> {
    let k = if kind == MatchKind::Comment {
        TEXT_K
    } else {
        CODE_K
    };
    let mut by_reference: HashMap<usize, Vec<(usize, usize)>> = HashMap::new();
    for &(position, reference, reference_position) in matches {
        by_reference
            .entry(reference)
            .or_default()
            .push((position, reference_position));
    }
    let mut result = Vec::new();
    for (reference, mut positions) in by_reference {
        positions.sort_unstable();
        positions.dedup();
        let reference_list = reference_tokens(&references[reference]);
        let mut start = 0;
        while start < positions.len() {
            let mut end = start;
            while end + 1 < positions.len() && positions[end + 1].0 <= positions[end].0 + MERGE_GAP
            {
                end += 1;
            }
            let group = &positions[start..=end];
            start = end + 1;
            if kind == MatchKind::Renamed && group.len() < MIN_RENAMED_FINGERPRINTS {
                continue;
            }
            let first = group[0].0;
            let last = group[group.len() - 1].0 + k - 1;
            let reference_first = group
                .iter()
                .map(|(_, position)| *position)
                .min()
                .unwrap_or(0);
            let reference_last = group
                .iter()
                .map(|(_, position)| *position)
                .max()
                .unwrap_or(0)
                + k
                - 1;
            result.push(Match {
                kind,
                candidate,
                candidate_lines: (
                    candidate_tokens[first].line,
                    candidate_tokens[last.min(candidate_tokens.len() - 1)].line,
                ),
                reference,
                reference_lines: (
                    reference_list[reference_first].line,
                    reference_list[reference_last.min(reference_list.len() - 1)].line,
                ),
                fingerprints: group.len(),
            });
        }
    }
    result
}

#[cfg(test)]
mod tests;
