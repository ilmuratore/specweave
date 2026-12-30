//! Splits a source file into the pieces that the code index searches: functions, types, macros
//! and declarations for C and Rust, found with tree-sitter; labels and macros for assembly; and
//! runs of lines for the rest of the file and for other languages. Every line of the file with
//! text belongs to exactly one piece.

use tree_sitter::{Node, Parser};

/// The longest run of lines outside functions and types, and of a file in another language.
const MAX_RUN_LINES: u32 = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    C,
    Rust,
    /// GNU, NASM or MASM assembly.
    Asm,
    Other,
}

impl Language {
    pub fn of(path: &str) -> Self {
        let extension = path.rsplit_once('.').map(|(_, extension)| extension);
        match extension {
            Some("c" | "h") => Language::C,
            Some("rs") => Language::Rust,
            Some("s" | "S" | "asm") => Language::Asm,
            // Such as `spinup.asm_uefi_x86_64`, assembly built for one target.
            Some(extension) if extension.starts_with("asm_") => Language::Asm,
            _ => Language::Other,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Language::C => "c",
            Language::Rust => "rust",
            Language::Asm => "asm",
            Language::Other => "other",
        }
    }
}

/// One piece of a file, with lines counted from 1 and both ends included.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Chunk {
    /// `function`, `struct`, `macro`, `declaration` and so on, or `lines` for a run of lines.
    pub kind: &'static str,
    pub name: Option<String>,
    pub start_line: u32,
    pub end_line: u32,
}

/// The pieces of `text`, in the order of the file.
pub fn chunks(language: Language, text: &str) -> Vec<Chunk> {
    let mut items = match language {
        Language::C => parse(text, tree_sitter_c::LANGUAGE.into(), c_item, C_CONTAINERS),
        Language::Rust => parse(text, tree_sitter_rust::LANGUAGE.into(), rust_item, &[]),
        Language::Asm => asm_items(text),
        Language::Other => Vec::new(),
    };
    items.sort_by_key(|chunk| chunk.start_line);
    // Items never overlap, as they are siblings or nested in containers that are not items;
    // a parse that recovered from errors is the exception, and the later item is dropped.
    let mut kept: Vec<Chunk> = Vec::with_capacity(items.len());
    for item in items {
        if kept
            .last()
            .is_none_or(|last| item.start_line > last.end_line)
        {
            kept.push(item);
        }
    }

    let lines: Vec<&str> = text.lines().collect();
    let total = u32::try_from(lines.len()).unwrap_or(u32::MAX);
    let mut result = Vec::new();
    let mut next = 1;
    for item in kept {
        push_runs(&lines, next, item.start_line - 1, &mut result);
        next = item.end_line + 1;
        result.push(item);
    }
    push_runs(&lines, next, total, &mut result);
    result
}

/// Runs of at most [`MAX_RUN_LINES`] lines between `first` and `last`, without the blank lines
/// at their ends; a run of blank lines only is left out.
fn push_runs(lines: &[&str], first: u32, last: u32, out: &mut Vec<Chunk>) {
    let blank = |line: u32| {
        lines
            .get(line as usize - 1)
            .is_none_or(|text| text.trim().is_empty())
    };
    let mut start = first;
    while start <= last {
        while start <= last && blank(start) {
            start += 1;
        }
        if start > last {
            break;
        }
        let mut end = (start + MAX_RUN_LINES - 1).min(last);
        let next = end + 1;
        while end > start && blank(end) {
            end -= 1;
        }
        out.push(Chunk {
            kind: "lines",
            name: None,
            start_line: start,
            end_line: end,
        });
        start = next;
    }
}

type ItemOf = fn(Node, &[u8], &str) -> Item;

enum Item {
    /// A piece of its own, with its kind and name.
    Piece(&'static str, Option<String>),
    /// A node whose children are looked at, with the prefix of their names.
    Container(String),
    /// A comment or an attribute: it goes with the item right after it.
    Leading,
    Other,
}

/// Nodes of C that hold top-level items: the file, preprocessor conditionals and `extern "C"`.
const C_CONTAINERS: &[&str] = &[
    "translation_unit",
    "preproc_if",
    "preproc_ifdef",
    "preproc_else",
    "preproc_elif",
    "preproc_elifdef",
    "linkage_specification",
    "declaration_list",
];

fn parse(
    text: &str,
    language: tree_sitter::Language,
    item_of: ItemOf,
    containers: &[&str],
) -> Vec<Chunk> {
    let mut parser = Parser::new();
    if parser.set_language(&language).is_err() {
        return Vec::new();
    }
    let Some(tree) = parser.parse(text, None) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    collect(
        tree.root_node(),
        text.as_bytes(),
        "",
        item_of,
        containers,
        &mut out,
    );
    out
}

fn collect(
    node: Node,
    source: &[u8],
    prefix: &str,
    item_of: ItemOf,
    containers: &[&str],
    out: &mut Vec<Chunk>,
) {
    let mut cursor = node.walk();
    // The first line of the comments and attributes right before the next child.
    let mut leading: Option<(u32, u32)> = None;
    for child in node.children(&mut cursor) {
        let start = line_of(child.start_position().row);
        let end = end_line(child);
        match item_of(child, source, prefix) {
            Item::Leading => {
                leading = match leading {
                    Some((first, last)) if start <= last + 1 => Some((first, end)),
                    _ => Some((start, end)),
                };
            }
            Item::Piece(kind, name) => {
                let first = match leading {
                    Some((first, last)) if start <= last + 1 => first,
                    _ => start,
                };
                out.push(Chunk {
                    kind,
                    name,
                    start_line: first,
                    end_line: end,
                });
                leading = None;
            }
            Item::Container(prefix) => {
                let inner = match child.child_by_field_name("body") {
                    Some(body) => body,
                    None => child,
                };
                collect(inner, source, &prefix, item_of, containers, out);
                leading = None;
            }
            Item::Other => {
                if containers.contains(&child.kind()) {
                    collect(child, source, prefix, item_of, containers, out);
                }
                leading = None;
            }
        }
    }
}

fn c_item(node: Node, source: &[u8], _prefix: &str) -> Item {
    match node.kind() {
        "comment" => Item::Leading,
        "function_definition" => Item::Piece("function", declarator_name(node, source)),
        "type_definition" => Item::Piece("typedef", declarator_name(node, source)),
        "preproc_def" | "preproc_function_def" => {
            Item::Piece("macro", field_text(node, "name", source))
        }
        "struct_specifier" | "union_specifier" | "enum_specifier" => {
            if node.child_by_field_name("body").is_some() {
                Item::Piece(tag_kind(node.kind()), field_text(node, "name", source))
            } else {
                Item::Other
            }
        }
        "declaration" => match declarator_name(node, source) {
            Some(name) => Item::Piece("declaration", Some(name)),
            // `struct foo { ... };` declares only the type.
            None => match node.child_by_field_name("type") {
                Some(tag) if tag.child_by_field_name("body").is_some() => {
                    Item::Piece(tag_kind(tag.kind()), field_text(tag, "name", source))
                }
                _ => Item::Other,
            },
        },
        _ => Item::Other,
    }
}

fn tag_kind(kind: &str) -> &'static str {
    match kind {
        "union_specifier" => "union",
        "enum_specifier" => "enum",
        _ => "struct",
    }
}

/// The name a C declarator introduces: the identifier at the end of its chain of declarators.
fn declarator_name(node: Node, source: &[u8]) -> Option<String> {
    let mut current = node.child_by_field_name("declarator")?;
    loop {
        match current.kind() {
            "identifier" | "field_identifier" | "type_identifier" => {
                return current.utf8_text(source).ok().map(str::to_string);
            }
            _ => {
                current = current.child_by_field_name("declarator").or_else(|| {
                    // A parenthesized declarator, as in `int (*handler)(void)`.
                    let mut cursor = current.walk();
                    current.named_children(&mut cursor).find(|child| {
                        child.kind().ends_with("declarator") || child.kind() == "identifier"
                    })
                })?;
            }
        }
    }
}

fn rust_item(node: Node, source: &[u8], prefix: &str) -> Item {
    let named = |kind| {
        Item::Piece(
            kind,
            field_text(node, "name", source).map(|name| format!("{prefix}{name}")),
        )
    };
    match node.kind() {
        "line_comment" | "block_comment" | "attribute_item" => Item::Leading,
        "function_item" | "function_signature_item" => named("function"),
        "struct_item" => named("struct"),
        "enum_item" => named("enum"),
        "union_item" => named("union"),
        "trait_item" => named("trait"),
        "type_item" => named("type"),
        "const_item" => named("const"),
        "static_item" => named("static"),
        "macro_definition" => named("macro"),
        "impl_item" => {
            let name = field_text(node, "type", source).unwrap_or_default();
            Item::Container(format!("{prefix}{name}::"))
        }
        "mod_item" if node.child_by_field_name("body").is_some() => {
            let name = field_text(node, "name", source).unwrap_or_default();
            Item::Container(format!("{prefix}{name}::"))
        }
        _ => Item::Other,
    }
}

/// The pieces of an assembly file: each global label or macro with the lines up to the next one,
/// and the comments right before it. Local labels (`.L…` in GNU syntax, `.…` in NASM, numeric)
/// stay inside the piece they are in.
fn asm_items(text: &str) -> Vec<Chunk> {
    let lines: Vec<&str> = text.lines().collect();
    let mut starts: Vec<(usize, &'static str, String)> = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if let Some((kind, name)) = asm_symbol(line) {
            starts.push((index, kind, name));
        }
    }
    let mut items = Vec::new();
    for (position, (index, kind, name)) in starts.iter().enumerate() {
        // The comments and declarations right before the symbol belong to it.
        let floor = if position == 0 {
            0
        } else {
            starts[position - 1].0 + 1
        };
        let mut first = *index;
        while first > floor
            && (is_asm_comment(lines[first - 1]) || is_asm_declaration(lines[first - 1]))
        {
            first -= 1;
        }
        let next = starts
            .get(position + 1)
            .map_or(lines.len(), |(next, _, _)| *next);
        let mut last = next.saturating_sub(1).max(*index);
        // Comments and declarations of the next symbol, and blank lines, are not part of this one.
        while last > *index
            && (lines[last].trim().is_empty()
                || is_asm_comment(lines[last])
                || is_asm_declaration(lines[last]))
        {
            last -= 1;
        }
        items.push(Chunk {
            kind,
            name: Some(name.clone()),
            start_line: line_of(first),
            end_line: line_of(last),
        });
    }
    items
}

/// The macro or global label that `line` starts, if any.
fn asm_symbol(line: &str) -> Option<(&'static str, String)> {
    let code = line
        .split([';', '#'])
        .next()
        .unwrap_or_default()
        .split("//")
        .next()
        .unwrap_or_default()
        .trim();
    let mut words = code.split_whitespace();
    let first = words.next()?;
    match first.to_ascii_lowercase().as_str() {
        ".macro" | "%macro" | "%imacro" => {
            return words
                .next()
                .map(|name| ("macro", name.trim_end_matches(',').to_string()));
        }
        _ => {}
    }
    // MASM: `name PROC` and `name MACRO`.
    if let Some(second) = words.next() {
        match second.to_ascii_lowercase().as_str() {
            "proc" if is_asm_name(first) => return Some(("label", first.to_string())),
            "macro" if is_asm_name(first) => return Some(("macro", first.to_string())),
            _ => {}
        }
    }
    let label = code.split_once(':')?.0.trim();
    let local = label.starts_with('.') || label.starts_with("@@");
    (is_asm_name(label) && !local).then(|| ("label", label.to_string()))
}

fn is_asm_name(name: &str) -> bool {
    name.chars()
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == '_' || first == '.')
        && name.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '_' | '.' | '$' | '@' | '?')
        })
}

/// A declaration that goes with the symbol after it: visibility, type or alignment.
fn is_asm_declaration(line: &str) -> bool {
    let directive = line
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    matches!(
        directive.as_str(),
        ".globl"
            | ".global"
            | "global"
            | ".type"
            | ".hidden"
            | ".weak"
            | ".align"
            | ".p2align"
            | ".balign"
            | "align"
            | "public"
    )
}

fn is_asm_comment(line: &str) -> bool {
    let line = line.trim_start();
    !line.is_empty()
        && (line.starts_with(';')
            || line.starts_with('#')
                && !line.starts_with("#include")
                && !line.starts_with("#define")
            || line.starts_with("//")
            || line.starts_with("/*")
            || line.starts_with('*'))
}

fn field_text(node: Node, field: &str, source: &[u8]) -> Option<String> {
    node.child_by_field_name(field)?
        .utf8_text(source)
        .ok()
        .map(str::to_string)
}

fn line_of(row: usize) -> u32 {
    u32::try_from(row + 1).unwrap_or(u32::MAX)
}

/// The last line of `node`: a node that ends at the start of a line ends on the line before.
fn end_line(node: Node) -> u32 {
    let end = node.end_position();
    let row = if end.column == 0 && end.row > node.start_position().row {
        end.row - 1
    } else {
        end.row
    };
    line_of(row)
}

/// The words of the identifiers in `text` written in camel case, split and in lower case, so that
/// `XhcCreateUsbHc` is found by `create usb`. Identifiers with underscores need nothing: the
/// tokenizer of the index already splits them.
pub fn identifier_words(text: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for identifier in text
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .filter(|identifier| !identifier.is_empty())
    {
        for part in identifier.split('_') {
            let parts = camel_parts(part);
            if parts.len() > 1 && seen.insert(part.to_string()) {
                words.extend(parts.into_iter().map(|part| part.to_ascii_lowercase()));
            }
        }
    }
    words.join(" ")
}

/// `XhcCreateUsbHc` → `Xhc Create Usb Hc`; `USBHCI2Status` → `USBHCI2 Status`.
fn camel_parts(identifier: &str) -> Vec<&str> {
    let bytes = identifier.as_bytes();
    let mut parts = Vec::new();
    let mut start = 0;
    for index in 1..bytes.len() {
        let previous = bytes[index - 1];
        let current = bytes[index];
        let next_is_lower = bytes.get(index + 1).is_some_and(u8::is_ascii_lowercase);
        let boundary = (previous.is_ascii_lowercase() && current.is_ascii_uppercase())
            || (previous.is_ascii_uppercase() && current.is_ascii_uppercase() && next_is_lower)
            || (previous.is_ascii_digit() && current.is_ascii_uppercase() && next_is_lower);
        if boundary {
            parts.push(&identifier[start..index]);
            start = index;
        }
    }
    parts.push(&identifier[start..]);
    parts
}

#[cfg(test)]
mod tests;
