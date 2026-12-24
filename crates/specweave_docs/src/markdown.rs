use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Debug, PartialEq, Eq)]
pub struct MarkdownDocument {
    /// The first level-1 heading.
    pub title: Option<String>,
    /// Text before the first heading, then one section per heading.
    pub sections: Vec<MarkdownSection>,
}

#[derive(Debug, PartialEq, Eq)]
pub struct MarkdownSection {
    pub heading: Option<String>,
    pub text: String,
}

pub fn parse(source: &str) -> MarkdownDocument {
    let options = Options::ENABLE_TABLES | Options::ENABLE_YAML_STYLE_METADATA_BLOCKS;
    let mut title = None;
    let mut sections = vec![MarkdownSection {
        heading: None,
        text: String::new(),
    }];
    let mut heading: Option<(HeadingLevel, String)> = None;
    let mut in_metadata = false;

    for event in Parser::new_ext(source, options) {
        match event {
            Event::Start(Tag::MetadataBlock(_)) => in_metadata = true,
            Event::End(TagEnd::MetadataBlock(_)) => in_metadata = false,
            _ if in_metadata => {}
            Event::Start(Tag::Heading { level, .. }) => heading = Some((level, String::new())),
            Event::End(TagEnd::Heading(_)) => {
                if let Some((level, text)) = heading.take() {
                    let text = text.trim().to_string();
                    if level == HeadingLevel::H1 && title.is_none() {
                        title = Some(text.clone());
                    }
                    sections.push(MarkdownSection {
                        heading: Some(text),
                        text: String::new(),
                    });
                }
            }
            Event::Text(text) | Event::Code(text) => match &mut heading {
                Some((_, heading_text)) => heading_text.push_str(&text),
                None => push_text(&mut sections, &text),
            },
            Event::SoftBreak | Event::HardBreak => match &mut heading {
                Some((_, heading_text)) => heading_text.push(' '),
                None => push_text(&mut sections, "\n"),
            },
            Event::End(TagEnd::Paragraph | TagEnd::Item | TagEnd::TableRow | TagEnd::CodeBlock) => {
                push_text(&mut sections, "\n")
            }
            Event::End(TagEnd::TableCell) => push_text(&mut sections, "\t"),
            _ => {}
        }
    }

    for section in &mut sections {
        section.text = section.text.trim().to_string();
    }
    sections.retain(|section| section.heading.is_some() || !section.text.is_empty());
    MarkdownDocument { title, sections }
}

fn push_text(sections: &mut [MarkdownSection], text: &str) {
    if let Some(section) = sections.last_mut() {
        section.text.push_str(text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pretty_assertions::assert_eq;

    #[test]
    fn splits_sections_at_headings_and_skips_front_matter() {
        let document = parse(
            "---\ncovers: [kernel]\n---\n# ADR-9101 Energia\n\nIntroduzione.\n\n## Decisione\n\nUsare `HWP` e CPPC.\n\n- punto uno\n- punto due\n",
        );
        assert_eq!(document.title.as_deref(), Some("ADR-9101 Energia"));
        assert_eq!(
            document.sections,
            vec![
                MarkdownSection {
                    heading: Some("ADR-9101 Energia".into()),
                    text: "Introduzione.".into(),
                },
                MarkdownSection {
                    heading: Some("Decisione".into()),
                    text: "Usare HWP e CPPC.\npunto uno\npunto due".into(),
                },
            ]
        );
    }

    #[test]
    fn keeps_text_before_the_first_heading() {
        let document = parse("Testo senza titolo.\n");
        assert_eq!(document.title, None);
        assert_eq!(
            document.sections,
            vec![MarkdownSection {
                heading: None,
                text: "Testo senza titolo.".into(),
            }]
        );
    }
}
