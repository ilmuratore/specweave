use calamine::{Data, Reader};
use quick_xml::{Reader as XmlReader, events::Event};
use scraper::{Html, Selector};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{Cursor, Read, Seek},
    path::Path,
};
use studio_core::{Result, StudioError};
use zip::ZipArchive;

const MAX_ARCHIVE_ENTRIES: usize = 10_000;
const MAX_ARCHIVE_MEMBER_BYTES: u64 = 16 * 1024 * 1024;
const MAX_ARCHIVE_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_ARCHIVE_RATIO: u64 = 200;

#[derive(Debug, Clone)]
pub struct ParsedPage {
    pub physical_page: Option<u64>,
    pub printed_page: Option<String>,
    pub section: Option<String>,
    pub locator: String,
    pub text: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct ParserMetadata {
    pub parser: String,
    pub version: String,
    pub state: String,
    pub notes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ParsedDocument {
    pub metadata: ParserMetadata,
    pub pages: Vec<ParsedPage>,
}

pub fn parse_path(path: &Path, format: &str, max_bytes: u64) -> Result<ParsedDocument> {
    let size = std::fs::metadata(path)?.len();
    if size > max_bytes {
        return Err(StudioError(format!(
            "File supera limite parser di {max_bytes} byte"
        )));
    }
    if format.eq_ignore_ascii_case("zip") {
        return parse_zip(File::open(path)?, max_bytes)
            .map_err(|error| StudioError(format!("{} ({})", error.0, path.display())));
    }
    let bytes = std::fs::read(path)?;
    parse_bytes(
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("document"),
        format,
        &bytes,
        max_bytes,
    )
}

pub fn parse_bytes(
    name: &str,
    format: &str,
    bytes: &[u8],
    max_bytes: u64,
) -> Result<ParsedDocument> {
    if bytes.len() as u64 > max_bytes {
        return Err(StudioError(format!(
            "Input supera limite parser di {max_bytes} byte"
        )));
    }
    match format.to_ascii_lowercase().as_str() {
        "pdf" => parse_pdf(bytes, max_bytes),
        "xlsx" | "xls" | "xlsb" | "ods" => parse_workbook(bytes, format),
        "zip" => parse_zip(Cursor::new(bytes), max_bytes),
        "html" | "htm" => parse_html(bytes),
        "xml" => parse_xml(bytes),
        "json" => parse_json(bytes),
        "csv" => parse_csv(bytes),
        "txt" | "md" | "markdown" | "rs" | "c" | "h" | "cc" | "cpp" | "hpp" | "asm" | "s"
        | "toml" | "yaml" | "yml" | "ps1" | "py" | "sh" | "bat" | "js" | "ts" | "go" | "java"
        | "cs" | "css" | "sql" | "lua" | "rb" | "php" | "swift" | "kt" | "dart" | "zig" | "ex"
        | "exs" | "cmake" | "makefile" => parse_text(bytes, "utf8-text", "1"),
        _ => Err(StudioError(format!("Parser non disponibile per {format}"))),
    }
    .map_err(|error| StudioError(format!("{} ({name})", error.0)))
}

fn parse_text(bytes: &[u8], parser: &str, version: &str) -> Result<ParsedDocument> {
    let text = std::str::from_utf8(bytes)
        .map_err(|error| StudioError(format!("UTF-8 non valido: {error}")))?
        .trim_start_matches('\u{feff}')
        .to_owned();
    Ok(ParsedDocument {
        metadata: ParserMetadata {
            parser: parser.into(),
            version: version.into(),
            state: if text.trim().is_empty() {
                "PARTIAL"
            } else {
                "VERIFIED"
            }
            .into(),
            notes: Vec::new(),
        },
        pages: vec![ParsedPage {
            physical_page: None,
            printed_page: None,
            section: text.lines().find_map(markdown_heading),
            locator: "text:0".into(),
            text,
        }],
    })
}

fn parse_pdf(bytes: &[u8], max_bytes: u64) -> Result<ParsedDocument> {
    let mut document = match lopdf::Document::load_mem(bytes) {
        Ok(document) => document,
        Err(lopdf::Error::InvalidPassword) => {
            return Err(StudioError("PDF cifrato: password richiesta".into()));
        }
        Err(error) => return Err(StudioError(format!("PDF non leggibile: {error}"))),
    };
    let encrypted_on_load = document.is_encrypted();
    let was_encrypted = document.was_encrypted() || encrypted_on_load;
    let mut notes = Vec::new();
    if encrypted_on_load {
        if let Some(permission_bits) = document
            .get_encrypted()
            .ok()
            .and_then(|dictionary| dictionary.get(b"P").ok())
            .and_then(|value| value.as_i64().ok())
        {
            notes.push(format!(
                "Restrizioni PDF dichiarate, campo /P: {permission_bits}"
            ));
        } else {
            notes.push("Permessi PDF dichiarati: UNKNOWN".into());
        }
        document
            .decrypt("")
            .map_err(|_| StudioError("PDF cifrato: password richiesta".into()))?;
        notes.push("Cifratura presente; accesso con password vuota riuscito".into());
    } else if was_encrypted {
        notes.push("Cifratura presente; lopdf ha aperto il documento con password vuota".into());
        notes.push(
            "Restrizioni correnti non esposte dal parser dopo l'accesso; stato UNKNOWN".into(),
        );
    }
    let page_numbers: Vec<u32> = document.get_pages().keys().copied().collect();
    let mut pages = Vec::with_capacity(page_numbers.len());
    let mut extracted = 0u64;
    let per_page = usize::try_from(max_bytes.min(4 * 1024 * 1024)).unwrap_or(4 * 1024 * 1024);
    for number in page_numbers {
        let text = document
            .extract_text_with_limit(&[number], per_page)
            .map_err(|error| StudioError(format!("Estrazione PDF pagina {number}: {error}")))?;
        extracted = extracted.saturating_add(text.len() as u64);
        if extracted > max_bytes {
            return Err(StudioError(format!(
                "Testo PDF estratto oltre limite di {max_bytes} byte"
            )));
        }
        pages.push(ParsedPage {
            physical_page: Some(number as u64),
            printed_page: None,
            section: None,
            locator: format!("pdf:page:{number}"),
            text,
        });
    }
    if pages.iter().all(|page| page.text.trim().is_empty()) {
        notes.push("Pagine senza testo estraibile; OCR richiesto e non eseguito".into());
    }
    Ok(ParsedDocument {
        metadata: ParserMetadata {
            parser: "lopdf".into(),
            version: "0.48.0".into(),
            state: if pages.iter().all(|page| page.text.trim().is_empty()) {
                "PARTIAL"
            } else {
                "VERIFIED"
            }
            .into(),
            notes,
        },
        pages,
    })
}

fn parse_html(bytes: &[u8]) -> Result<ParsedDocument> {
    let html = std::str::from_utf8(bytes)
        .map_err(|error| StudioError(format!("HTML non UTF-8: {error}")))?;
    let document = Html::parse_document(html);
    let text = document.root_element().text().collect::<Vec<_>>().join(" ");
    let title_selector = Selector::parse("title").expect("valid static selector");
    let title = document
        .select(&title_selector)
        .next()
        .map(|element| element.text().collect::<String>());
    let mut parsed = parse_text(text.as_bytes(), "scraper", "0.27.0")?;
    if let Some(title) = title.filter(|value| !value.trim().is_empty()) {
        parsed.metadata.notes.push(format!("Titolo HTML: {title}"));
    }
    parsed
        .metadata
        .notes
        .push("JavaScript e risorse remote non eseguiti".into());
    Ok(parsed)
}

fn parse_xml(bytes: &[u8]) -> Result<ParsedDocument> {
    let mut reader = XmlReader::from_reader(Cursor::new(bytes));
    reader.config_mut().trim_text(true);
    let mut buffer = Vec::new();
    let mut text = String::new();
    let mut elements: Vec<String> = Vec::new();
    loop {
        match reader.read_event_into(&mut buffer) {
            Ok(Event::Start(element)) => elements.push(element.name().as_ref().to_owned()),
            Ok(Event::End(element)) => {
                if elements.pop().as_deref() != Some(element.name().as_ref()) {
                    return Err(StudioError(
                        "Tag XML chiuso senza apertura corrispondente".into(),
                    ));
                }
            }
            Ok(Event::Empty(_)) => {}
            Ok(Event::Text(value)) => {
                let decoded = quick_xml::escape::unescape(&value)
                    .map_err(|error| StudioError(format!("XML testo non valido: {error}")))?;
                text.push_str(&decoded);
                text.push('\n');
            }
            Ok(Event::CData(value)) => {
                let decoded = value.xml10_content();
                text.push_str(&decoded);
                text.push('\n');
            }
            Ok(Event::Eof) => {
                if !elements.is_empty() {
                    return Err(StudioError(
                        "Documento XML terminato con elementi aperti".into(),
                    ));
                }
                break;
            }
            Ok(_) => {}
            Err(error) => return Err(StudioError(format!("XML non valido: {error}"))),
        }
        buffer.clear();
    }
    let mut parsed = parse_text(text.as_bytes(), "quick-xml", "0.42.0")?;
    parsed
        .metadata
        .notes
        .push("XML well-formedness verificata".into());
    Ok(parsed)
}

fn parse_json(bytes: &[u8]) -> Result<ParsedDocument> {
    let value: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|error| StudioError(format!("JSON non valido: {error}")))?;
    let text = serde_json::to_string_pretty(&value)
        .map_err(|error| StudioError(format!("Serializzazione JSON: {error}")))?;
    parse_text(text.as_bytes(), "serde_json", "1.0.149")
}

fn parse_csv(bytes: &[u8]) -> Result<ParsedDocument> {
    let text = std::str::from_utf8(bytes)
        .map_err(|error| StudioError(format!("CSV non UTF-8: {error}")))?;
    let rows = parse_csv_records(text)?;
    let normalized = rows
        .iter()
        .map(|row| row.join("\t"))
        .collect::<Vec<_>>()
        .join("\n");
    parse_text(normalized.as_bytes(), "specweave-csv", "1")
}

fn parse_csv_records(input: &str) -> Result<Vec<Vec<String>>> {
    let mut records = Vec::new();
    let mut record = Vec::new();
    let mut field = String::new();
    let mut chars = input.chars().peekable();
    let mut quoted = false;
    while let Some(character) = chars.next() {
        match character {
            '"' if quoted && chars.peek() == Some(&'"') => {
                chars.next();
                field.push('"');
            }
            '"' => quoted = !quoted,
            ',' if !quoted => record.push(std::mem::take(&mut field)),
            '\n' if !quoted => {
                record.push(std::mem::take(&mut field));
                records.push(std::mem::take(&mut record));
            }
            '\r' if !quoted => {}
            other => field.push(other),
        }
    }
    if quoted {
        return Err(StudioError("CSV con campo quotato non terminato".into()));
    }
    if !field.is_empty() || !record.is_empty() {
        record.push(field);
        records.push(record);
    }
    Ok(records)
}

fn parse_workbook(bytes: &[u8], format: &str) -> Result<ParsedDocument> {
    let cursor = Cursor::new(bytes);
    let mut workbook = calamine::open_workbook_auto_from_rs(cursor)
        .map_err(|error| StudioError(format!("Workbook non leggibile: {error}")))?;
    let names = workbook.sheet_names().to_owned();
    let sheet_count = names.len();
    let mut pages = Vec::new();
    let mut populated_cells = 0usize;
    let mut formula_cells = 0usize;
    let mut formula_read_failures = Vec::new();
    for name in names {
        let range = workbook
            .worksheet_range(&name)
            .map_err(|error| StudioError(format!("Foglio {name} non leggibile: {error}")))?;
        let formulas = match workbook.worksheet_formula(&name) {
            Ok(formulas) => Some(formulas),
            Err(error) => {
                formula_read_failures.push(format!("{name}: {error}"));
                None
            }
        };
        let (base_row, base_col) = range.start().unwrap_or((0, 0));
        for (row_offset, row) in range.rows().enumerate() {
            let mut cells = Vec::new();
            for (col_offset, value) in row.iter().enumerate() {
                let row_number = base_row + u32::try_from(row_offset).unwrap_or(u32::MAX) + 1;
                let col_number = base_col + u32::try_from(col_offset).unwrap_or(u32::MAX);
                let coordinate = format!("{}{}", column_name(col_number), row_number);
                let formula = formulas
                    .as_ref()
                    .and_then(|range| {
                        let (formula_row, formula_col) = range.start()?;
                        let absolute_row = base_row + u32::try_from(row_offset).ok()?;
                        let absolute_col = base_col + u32::try_from(col_offset).ok()?;
                        if absolute_row < formula_row || absolute_col < formula_col {
                            return None;
                        }
                        range.get((
                            usize::try_from(absolute_row - formula_row).ok()?,
                            usize::try_from(absolute_col - formula_col).ok()?,
                        ))
                    })
                    .filter(|value| !value.is_empty());
                if matches!(value, Data::Empty) && formula.is_none() {
                    continue;
                }
                populated_cells += 1;
                if formula.is_some() {
                    formula_cells += 1;
                }
                let cell_text = match formula {
                    Some(formula) => format!("{coordinate} formula={formula} cached={value}"),
                    None => format!("{coordinate}={value}"),
                };
                cells.push(cell_text);
            }
            if !cells.is_empty() {
                let locator = format!(
                    "xlsx:{name}:row:{}",
                    base_row + u32::try_from(row_offset).unwrap_or(u32::MAX) + 1
                );
                pages.push(ParsedPage {
                    physical_page: None,
                    printed_page: None,
                    section: Some(name.clone()),
                    locator,
                    text: cells.join("\n"),
                });
            }
        }
    }
    let formula_state = if formula_read_failures.is_empty() {
        "VERIFIED"
    } else {
        "PARTIAL"
    };
    let mut notes = vec![format!(
        "Formato {format}; fogli={sheet_count}; celle valorizzate={populated_cells}; formule={formula_cells}; formule solo lette, nessun ricalcolo"
    )];
    notes.extend(formula_read_failures);
    Ok(ParsedDocument {
        metadata: ParserMetadata {
            parser: "calamine".into(),
            version: "0.40.0".into(),
            state: formula_state.into(),
            notes,
        },
        pages,
    })
}

fn column_name(mut column: u32) -> String {
    let mut name = String::new();
    loop {
        let remainder = column % 26;
        name.insert(0, char::from(b'A' + remainder as u8));
        if column < 26 {
            break;
        }
        column = column / 26 - 1;
    }
    name
}

fn parse_zip<R: Read + Seek>(reader: R, max_bytes: u64) -> Result<ParsedDocument> {
    let mut archive =
        ZipArchive::new(reader).map_err(|error| StudioError(format!("ZIP non valido: {error}")))?;
    let mut pages = Vec::new();
    let mut notes = Vec::new();
    let mut total_uncompressed = 0u64;
    let entry_limit = archive.len().min(MAX_ARCHIVE_ENTRIES);
    if archive.len() > entry_limit {
        notes.push(format!(
            "Archivio parziale: elaborate {entry_limit} di {} voci per il limite di sicurezza.",
            archive.len()
        ));
    }
    for index in 0..entry_limit {
        let mut member = archive
            .by_index(index)
            .map_err(|error| StudioError(format!("ZIP entry {index}: {error}")))?;
        if member.is_dir() {
            continue;
        }
        let member_name = member
            .name()
            .map_err(|error| StudioError(format!("ZIP entry {index}: {error}")))?
            .into_owned();
        let enclosed = member
            .enclosed_name()
            .ok_or_else(|| StudioError(format!("Percorso ZIP non sicuro: {member_name}")))?;
        if member
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            notes.push(format!(
                "Collegamento simbolico ignorato: {}",
                enclosed.display()
            ));
            continue;
        }
        let expected = member.size();
        let compressed = member.compressed_size().max(1);
        if expected > MAX_ARCHIVE_MEMBER_BYTES
            || expected > max_bytes
            || expected > compressed.saturating_mul(MAX_ARCHIVE_RATIO)
        {
            notes.push(format!(
                "Voce oltre limite, ignorata: {}",
                enclosed.display()
            ));
            continue;
        }
        let next_total = total_uncompressed.saturating_add(expected);
        if next_total > MAX_ARCHIVE_TOTAL_BYTES || next_total > max_bytes {
            notes.push(format!(
                "Elaborazione ZIP interrotta al limite cumulativo prima di: {}",
                enclosed.display()
            ));
            break;
        }
        total_uncompressed = next_total;
        let extension = enclosed
            .extension()
            .and_then(|value| value.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let supported = matches!(
            extension.as_str(),
            "txt"
                | "md"
                | "markdown"
                | "rs"
                | "c"
                | "h"
                | "cc"
                | "cpp"
                | "hpp"
                | "asm"
                | "s"
                | "toml"
                | "json"
                | "xml"
                | "html"
                | "htm"
                | "csv"
                | "yaml"
                | "yml"
                | "ps1"
                | "py"
                | "sh"
                | "cmake"
        );
        if !supported || matches!(extension.as_str(), "zip" | "xlsx" | "pdf" | "exe" | "dll") {
            notes.push(format!("Voce non estratta: {}", enclosed.display()));
            continue;
        }
        let mut content = Vec::with_capacity(expected as usize);
        member
            .by_ref()
            .take(expected.saturating_add(1))
            .read_to_end(&mut content)?;
        if content.len() as u64 != expected {
            return Err(StudioError(format!(
                "Dimensione incoerente: {}",
                enclosed.display()
            )));
        }
        let member_hash = Sha256::digest(&content)
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect::<String>();
        let text = parse_bytes(
            &enclosed.to_string_lossy(),
            &extension,
            &content,
            MAX_ARCHIVE_MEMBER_BYTES,
        )?;
        let member_path = enclosed.to_string_lossy().replace('\\', "/");
        for mut page in text.pages {
            page.section = Some(member_path.clone());
            page.locator = format!("zip:{member_path}@sha256:{member_hash}#{}", page.locator);
            pages.push(page);
        }
    }
    Ok(ParsedDocument {
        metadata: ParserMetadata {
            parser: "zip+registered-parsers".into(),
            version: "9.9.0".into(),
            state: if notes.is_empty() {
                "VERIFIED"
            } else {
                "PARTIAL"
            }
            .into(),
            notes,
        },
        pages,
    })
}

fn markdown_heading(line: &str) -> Option<String> {
    line.trim()
        .strip_prefix('#')
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::{parse_bytes, parse_csv_records};
    use lopdf::{
        Document, EncryptionState, EncryptionVersion, Permissions, Stream,
        content::{Content, Operation},
        dictionary,
    };
    use std::io::Cursor;
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn make_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
        let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
        for (name, value) in entries {
            writer
                .start_file(*name, SimpleFileOptions::default())
                .unwrap();
            std::io::Write::write_all(&mut writer, value).unwrap();
        }
        writer.finish().unwrap().into_inner()
    }

    fn synthetic_pdf() -> Vec<u8> {
        let mut document = Document::with_version("1.5");
        let pages_id = document.new_object_id();
        let font_id = document.add_object(dictionary! {
            "Type" => "Font", "Subtype" => "Type1", "BaseFont" => "Courier",
        });
        let resources_id =
            document.add_object(dictionary! { "Font" => dictionary! { "F1" => font_id } });
        let content = Content {
            operations: vec![
                Operation::new("BT", vec![]),
                Operation::new("Tf", vec!["F1".into(), 12.into()]),
                Operation::new("Td", vec![10.into(), 10.into()]),
                Operation::new(
                    "Tj",
                    vec![lopdf::Object::string_literal("Synthetic PDF text")],
                ),
                Operation::new("ET", vec![]),
            ],
        };
        let content_id =
            document.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
        let page_id = document.add_object(dictionary! {
            "Type" => "Page", "Parent" => pages_id, "Contents" => content_id,
            "Resources" => resources_id, "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()],
        });
        document.objects.insert(
            pages_id,
            lopdf::Object::Dictionary(dictionary! {
                "Type" => "Pages", "Kids" => vec![page_id.into()], "Count" => 1,
            }),
        );
        let catalog_id =
            document.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
        document.trailer.set("Root", catalog_id);
        let mut bytes = Vec::new();
        document.save_to(&mut bytes).unwrap();
        bytes
    }

    fn encrypted_pdf(user_password: &str) -> Vec<u8> {
        let mut document = Document::load_mem(&synthetic_pdf()).unwrap();
        document.trailer.set(
            "ID",
            lopdf::Object::Array(vec![
                lopdf::Object::String(vec![1; 16], lopdf::StringFormat::Literal),
                lopdf::Object::String(vec![2; 16], lopdf::StringFormat::Literal),
            ]),
        );
        let state = EncryptionState::try_from(EncryptionVersion::V2 {
            document: &document,
            owner_password: "owner-password",
            user_password,
            key_length: 128,
            permissions: Permissions::all(),
        })
        .unwrap();
        document.encrypt(&state).unwrap();
        let mut bytes = Vec::new();
        document.save_to(&mut bytes).unwrap();
        bytes
    }

    fn synthetic_xlsx() -> Vec<u8> {
        make_zip(&[
            ("[Content_Types].xml", br#"<?xml version="1.0"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Default Extension="xml" ContentType="application/xml"/><Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/><Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>"#),
            ("_rels/.rels", br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>"#),
            ("xl/workbook.xml", br#"<?xml version="1.0"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"><sheets><sheet name="Synthetic" sheetId="1" r:id="rId1"/></sheets></workbook>"#),
            ("xl/_rels/workbook.xml.rels", br#"<?xml version="1.0"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>"#),
            ("xl/worksheets/sheet1.xml", br#"<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>CPU</t></is></c><c r="B1"><f>1+1</f><v>2</v></c></row></sheetData></worksheet>"#),
        ])
    }

    #[test]
    fn parses_text_json_xml_html_and_csv_with_explicit_metadata() {
        for (format, input) in [
            ("md", b"# Synthetic\nBody".as_slice()),
            ("json", br#"{"key":"value"}"#.as_slice()),
            ("xml", b"<root>value</root>".as_slice()),
            (
                "html",
                b"<html><title>Synthetic</title><body>value</body></html>".as_slice(),
            ),
            ("csv", b"a,b\n1,2".as_slice()),
        ] {
            let parsed = parse_bytes("fixture", format, input, 1024).unwrap();
            assert!(!parsed.pages.is_empty(), "{format}");
            assert!(!parsed.metadata.parser.is_empty(), "{format}");
        }
    }

    #[test]
    fn csv_supports_quoted_commas_and_escaped_quotes() {
        assert_eq!(
            parse_csv_records("a,\"b,c\",\"say \"\"hi\"\"\"\n").unwrap(),
            vec![
                vec!["a", "b,c", "say \"hi\""]
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            ]
        );
    }

    #[test]
    fn reports_invalid_structured_data_instead_of_raw_success() {
        assert!(parse_bytes("fixture", "json", b"{invalid", 1024).is_err());
        assert!(parse_bytes("fixture", "xml", b"<root>", 1024).is_err());
    }

    #[test]
    fn parses_pdf_pages_without_claiming_printed_page_numbers() {
        let parsed = parse_bytes("synthetic.pdf", "pdf", &synthetic_pdf(), 1024 * 1024).unwrap();
        assert_eq!(parsed.pages.len(), 1);
        assert_eq!(parsed.pages[0].physical_page, Some(1));
        assert_eq!(parsed.pages[0].printed_page, None);
        assert!(parsed.pages[0].text.contains("Synthetic PDF text"));
    }

    #[test]
    fn encrypted_pdf_accessible_with_empty_password_is_distinguished_from_required_password() {
        let accessible = encrypted_pdf("");
        let parsed = parse_bytes("empty-password.pdf", "pdf", &accessible, 1024 * 1024).unwrap();
        assert!(
            parsed
                .metadata
                .notes
                .iter()
                .any(|note| note.contains("password vuota riuscito")
                    || note.contains("password vuota")),
            "{:?}",
            parsed.metadata
        );
        assert!(
            parsed
                .metadata
                .notes
                .iter()
                .any(|note| note.contains("/P:") || note.contains("Restrizioni correnti"))
        );
        let protected = encrypted_pdf("required-password");
        let error =
            parse_bytes("password-required.pdf", "pdf", &protected, 1024 * 1024).unwrap_err();
        assert!(error.0.contains("password richiesta"));
    }

    #[test]
    fn xlsx_formula_is_indexed_with_cached_value_and_not_evaluated() {
        let parsed = parse_bytes("synthetic.xlsx", "xlsx", &synthetic_xlsx(), 1024 * 1024).unwrap();
        assert_eq!(parsed.pages.len(), 1);
        assert!(parsed.pages[0].text.contains("CPU"), "{:?}", parsed.pages);
        assert!(
            parsed.pages[0].text.contains("formula=1+1"),
            "{:?}",
            parsed.pages
        );
        assert!(
            parsed.pages[0].text.contains("cached=2"),
            "{:?}",
            parsed.pages
        );
        assert!(
            parsed
                .metadata
                .notes
                .iter()
                .any(|note| note.contains("nessun ricalcolo"))
        );
    }

    #[test]
    fn zip_parses_supported_text_members_and_rejects_traversal() {
        let bytes = make_zip(&[("docs/readme.md", b"# Safe\nfixture")]);
        let parsed = parse_bytes("synthetic.zip", "zip", &bytes, 1024 * 1024).unwrap();
        assert_eq!(parsed.pages.len(), 1);
        assert_eq!(parsed.pages[0].section.as_deref(), Some("docs/readme.md"));
        let traversal = make_zip(&[("../escape.txt", b"must not leave archive")]);
        assert!(parse_bytes("traversal.zip", "zip", &traversal, 1024 * 1024).is_err());
        let large_content = vec![b'x'; 4096];
        let oversized = make_zip(&[("docs/large.txt", &large_content)]);
        let partial = parse_bytes("bounded.zip", "zip", &oversized, 512).unwrap();
        assert_eq!(partial.metadata.state, "PARTIAL");
        assert!(partial.pages.is_empty());
        assert!(
            parse_bytes(
                "truncated.zip",
                "zip",
                &bytes[..bytes.len() - 3],
                1024 * 1024
            )
            .is_err()
        );
    }

    #[test]
    fn zip_reports_partial_at_cumulative_limit_and_path_parser_streams_archive_file() {
        let pattern = (0..16 * 1024)
            .map(|index| b'a' + ((index * 17 + index / 7) % 26) as u8)
            .collect::<Vec<_>>();
        let payload = pattern.repeat(64);
        let bytes = make_zip(&[
            ("one.txt", &payload),
            ("two.txt", &payload),
            ("three.txt", &payload),
        ]);
        assert!(bytes.len() < 128 * 1024);
        let partial = parse_bytes("bounded.zip", "zip", &bytes, 2 * 1024 * 1024).unwrap();
        assert_eq!(partial.metadata.state, "PARTIAL");
        assert_eq!(partial.pages.len(), 2);
        assert!(
            partial
                .metadata
                .notes
                .iter()
                .any(|note| note.contains("limite cumulativo"))
        );

        let path =
            std::env::temp_dir().join(format!("specweave-stream-{}.zip", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        let streamed = super::parse_path(&path, "zip", 2 * 1024 * 1024).unwrap();
        assert_eq!(streamed.pages.len(), 2);
        assert_eq!(streamed.metadata.state, "PARTIAL");
        std::fs::remove_file(path).unwrap();
    }
}
