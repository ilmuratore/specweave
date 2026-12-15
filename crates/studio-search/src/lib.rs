use studio_core::{Result, SearchHit, StudioError, stable_label};
use studio_database::Database;

const ALIASES: &[(&str, &[&str])] = &[
    ("avx512", &["avx512", "avx 512", "avx-512"]),
    ("avx-512", &["avx512", "avx 512", "avx-512"]),
    ("x2apic", &["x2apic", "x2 apic"]),
    ("pcid", &["pcid", "process context identifier"]),
    ("amd64", &["amd64", "x86 64", "x86-64"]),
];

pub fn fts_query(input: &str) -> Option<String> {
    let tokens = tokenize(input);
    if tokens.is_empty() {
        return None;
    }
    Some(
        tokens
            .iter()
            .map(|token| {
                if let Some((_, variants)) = ALIASES
                    .iter()
                    .find(|(alias, _)| *alias == token.to_lowercase())
                {
                    let alternatives = variants
                        .iter()
                        .map(|term| format!("\"{term}\""))
                        .collect::<Vec<_>>()
                        .join(" OR ");
                    format!("({alternatives})")
                } else {
                    format!("\"{}\"", token.replace('"', ""))
                }
            })
            .collect::<Vec<_>>()
            .join(" AND "),
    )
}

fn tokenize(input: &str) -> Vec<String> {
    let chars: Vec<char> = input.chars().collect();
    let mut result = Vec::new();
    let mut token = String::new();
    for (index, ch) in chars.iter().copied().enumerate() {
        if ch.is_alphanumeric()
            || ch == '_'
            || (ch == '-'
                && !token.is_empty()
                && chars
                    .get(index + 1)
                    .is_some_and(|next| next.is_alphanumeric()))
        {
            token.push(ch);
        } else if !token.is_empty() {
            result.push(std::mem::take(&mut token));
        }
    }
    if !token.is_empty() {
        result.push(token);
    }
    result
}

pub fn search_documents(database: &Database, query: &str, limit: u64) -> Result<Vec<SearchHit>> {
    let Some(terms) = fts_query(query) else {
        return Ok(Vec::new());
    };
    let limit = limit.clamp(1, 1000).to_string();
    let rows = database.query(
        "SELECT f.label,f.path,f.locator,snippet(content_fts,3,'[',']',' … ',24),d.id,d.title,d.producer,d.revision,d.sha256 FROM content_fts f JOIN documents d ON d.path=f.path WHERE content_fts MATCH ?1 AND d.source_type='SOURCE_DOCUMENT' LIMIT ?2",
        &[&terms, &limit],
    ).map_err(|error| StudioError(format!("Ricerca FTS5 non riuscita: {error}")))?;
    Ok(rows
        .iter()
        .map(|row| {
            let id = row.text(4).unwrap_or_default().to_owned();
            let locator = row.text(2).unwrap_or_default().to_owned();
            let stored_label = row.text(0).unwrap_or_default().to_owned();
            SearchHit {
                stable_label: stable_label(&id, &locator, &stored_label),
                stored_label,
                document_id: id,
                title: row.text(5).unwrap_or_default().to_owned(),
                producer: row.text(6).unwrap_or_default().to_owned(),
                revision: row.text(7).map(str::to_owned),
                path: row.text(1).unwrap_or_default().to_owned(),
                locator,
                snippet: row.text(3).unwrap_or_default().to_owned(),
                sha256: row.text(8).map(str::to_owned),
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::{fts_query, tokenize};

    #[test]
    fn query_terms_and_aliases_follow_the_legacy_cli() {
        assert_eq!(
            fts_query("Secure Boot").as_deref(),
            Some("\"Secure\" AND \"Boot\"")
        );
        assert_eq!(
            fts_query("x2APIC").as_deref(),
            Some("(\"x2apic\" OR \"x2 apic\")")
        );
        assert_eq!(
            fts_query("AVX-512").as_deref(),
            Some("(\"avx512\" OR \"avx 512\" OR \"avx-512\")")
        );
    }

    #[test]
    fn tokenization_handles_hyphenated_hardware_names() {
        assert_eq!(tokenize("x86-64 / AVX-512"), ["x86-64", "AVX-512"]);
    }
}
