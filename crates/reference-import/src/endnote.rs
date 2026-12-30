//! EndNote XML defaults are type-dependent. Preserve the original record even
//! when a custom field can be mapped to a standard field.

use crate::record::{ImportedRecord, ParseError, person};
use reference_domain::{Author, ReferenceKind};
use roxmltree::{Document, Node, ParsingOptions};

pub(super) fn parse(text: &str) -> Result<Vec<ImportedRecord>, ParseError> {
    if let Some((decl, _)) = text.strip_prefix("<?xml").and_then(|s| s.split_once("?>"))
        && let Some((_, rest)) = decl.split_once("encoding")
        && let Some(encoding) = rest.split(['"', '\'']).nth(1)
        && !encoding.eq_ignore_ascii_case("utf-8")
        && !encoding.eq_ignore_ascii_case("utf8")
    {
        return Err(ParseError::InvalidEncoding);
    }
    // No DTD or external entity resolver. Only read from the supplied slice.
    let doc = Document::parse_with_options(
        text,
        ParsingOptions {
            allow_dtd: false,
            entity_resolver: None,
            ..Default::default()
        },
    )
    .map_err(|_| ParseError::Malformed)?;
    let root = doc.root_element();
    let container = match root.tag_name().name() {
        "xml" => root
            .children()
            .find(|n| n.has_tag_name("records"))
            .ok_or(ParseError::Malformed)?,
        "records" => root,
        "record" => return Ok(vec![record(text, root)]),
        _ => return Err(ParseError::Malformed),
    };
    container
        .children()
        .filter(Node::is_element)
        .map(|node| {
            if !node.has_tag_name("record") {
                return Err(ParseError::Malformed);
            }
            Ok(record(text, node))
        })
        .collect()
}

fn contents(node: Node<'_, '_>) -> String {
    node.descendants()
        .filter(Node::is_text)
        .filter_map(|n| n.text())
        .collect()
}

fn numeric_pmid(value: &str) -> Option<&str> {
    let digits = match value.split_once(':') {
        Some((label, rest)) if label.trim().eq_ignore_ascii_case("pmid") => rest.trim(),
        _ => value,
    };
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some(digits)
}

fn record(text: &str, node: Node<'_, '_>) -> ImportedRecord {
    let reference = node.children().find(|n| n.has_tag_name("ref-type"));
    let name = reference
        .and_then(|n| n.attribute("name"))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let code = reference
        .and_then(|n| n.text())
        .map(str::trim)
        .unwrap_or_default();
    let kind = match name {
        Some("Generic") => ReferenceKind::Document,
        Some("Conference Proceedings") => ReferenceKind::ConferenceProceeding,
        Some(s) => ReferenceKind::ALL
            .iter()
            .copied()
            .find(|kind| kind.name_en().eq_ignore_ascii_case(s))
            .unwrap_or(ReferenceKind::Other),
        None => numeric_type(code),
    };
    let mut row = ImportedRecord::new(&text[node.range()], kind);
    if kind == ReferenceKind::Other {
        row.warn("Check source type");
    }
    if let Some(name) = name {
        row.field("source-type", name);
    }
    if !code.is_empty() {
        row.field("source-type-code", code);
    }

    let mut library = None;
    let mut number = None;
    let mut accession_pmids = Vec::new();
    // Recurse through known containers only. A private subtree is a single
    // field, never a new record or a source of attachment instructions.
    let mut nodes: Vec<_> = node.children().rev().filter(Node::is_element).collect();
    while let Some(field) = nodes.pop() {
        let tag = field.tag_name().name();
        if matches!(
            tag,
            "titles"
                | "periodical"
                | "contributors"
                | "authors"
                | "secondary-authors"
                | "tertiary-authors"
                | "subsidiary-authors"
                | "translated-authors"
                | "dates"
                | "pub-dates"
                | "keywords"
                | "urls"
                | "pdf-urls"
                | "text-urls"
                | "related-urls"
                | "image-urls"
                | "foreign-keys"
        ) {
            nodes.extend(field.children().rev().filter(Node::is_element));
            continue;
        }
        let value = contents(field);
        let v = value.trim();
        let parent = field
            .parent_element()
            .map(|p| p.tag_name().name())
            .unwrap_or_default();
        match tag {
            "ref-type" => {}
            "database" => {
                if let Some(db) = field
                    .attribute("name")
                    .or_else(|| (!v.is_empty()).then_some(v))
                {
                    row.field("source-library", db);
                }
            }
            "key" if parent == "foreign-keys" && field.attribute("app") == Some("EN") => {
                if let Some(id) = field.attribute("db-id") {
                    row.field("library-id", id);
                    library = Some(id);
                }
                if !v.is_empty() {
                    number.get_or_insert_with(|| v.to_owned());
                }
            }
            "rec-number" if !v.is_empty() => {
                number = Some(v.to_owned());
                row.field("record-number", v);
            }
            _ if v.is_empty() => {}
            "title" => row.work.title = v.into(),
            "secondary-title" => row.work.container_title = Some(v.into()),
            "full-title" => {
                row.work.container_title.get_or_insert_with(|| v.into());
            }
            "author" => match parent {
                "authors" | "record" => {
                    row.work
                        .authors
                        .push(if let Some(group) = v.strip_suffix(',') {
                            Author::Organization(group.trim_end().into())
                        } else {
                            person(v)
                        })
                }
                "secondary-authors" if kind == ReferenceKind::Thesis => row.field("advisor", v),
                "secondary-authors" => row.field("editor", v),
                "tertiary-authors" => row.field("series-editor", v),
                "translated-authors" => row.field("translated-author", v),
                "subsidiary-authors" => row.field("translator", v),
                _ => row.unmapped(parent, v),
            },
            "year" => row.date(v),
            "abstract" => row.work.abstract_text = Some(v.into()),
            "electronic-resource-num" | "doi"
                if v.starts_with("10.")
                    || v.to_ascii_lowercase().contains("doi.org/")
                    || v.to_ascii_lowercase().starts_with("doi:") =>
            {
                row.doi(v)
            }
            "pmid" => row.pmid(numeric_pmid(v).unwrap_or(v)),
            "accession-num" => {
                row.field("accession-number", v);
                if let Some(id) = numeric_pmid(v) {
                    accession_pmids.push(id.to_owned());
                }
            }
            "url" if matches!(parent, "pdf-urls" | "text-urls" | "image-urls") => {
                row.attachments.push(v.into())
            }
            _ => {
                if let Some(key) = mapped(tag, kind) {
                    row.field(key, v);
                    if tag.starts_with("custom") {
                        row.warn("Verify customized EndNote fields");
                    }
                } else {
                    row.unmapped(tag, v);
                }
            }
        }
    }
    // Resolve accessions last so explicit PMIDs win in either XML order.
    // The shared setter retains conflicting IDs for review before matching.
    for id in accession_pmids {
        row.pmid(&id);
    }
    row.source_id = number.map(|n| match library {
        Some(id) => format!("{id}:{n}"),
        None => n,
    });
    row
}

fn mapped(tag: &str, kind: ReferenceKind) -> Option<&str> {
    use reference_domain::ReferenceKind::*;
    Some(match tag {
        "call-num" => "call-number",
        "auth-address" | "auth-affiliation" | "auth-affiliaton" => "affiliation",
        "abstract-language" => "other-abstract-language",
        "work-type" => "publication-type",
        "pub-location" => "place",
        "date" => "publication-date",
        "abbr-1" | "abbr-2" | "abbr-3" | "alt-title" => "journal-abbreviation",
        "number" if kind == Report => "report-number",
        "number" if kind == Patent => "registration-number",
        "number" => "issue",
        "isbn"
            if matches!(
                kind,
                JournalArticle | ElectronicArticle | MagazineArticle | NewspaperArticle
            ) =>
        {
            "issn"
        }
        "edition" if kind == JournalArticle => "epub-date",
        "custom2" | "custom-2" if kind == JournalArticle => "pmcid",
        "custom3" | "custom-3" if kind == ElectronicArticle => "pmcid",
        "publisher" if kind == Thesis => "university",
        "remote-database-name" => "database-name",
        "remote-database-provider" => "database-provider",
        "short-title" | "translated-title" | "volume" | "pages" | "edition" | "publisher"
        | "isbn" | "issn" | "keyword" | "label" | "research-notes" | "notes" | "language"
        | "access-date" | "url" | "section" | "part" | "copyright" | "series"
        | "article-number" | "pmcid" | "nihmsid" => tag,
        _ => return None,
    })
}

fn numeric_type(code: &str) -> ReferenceKind {
    use reference_domain::ReferenceKind::*;
    match code {
        "5" => Chapter,
        "6" => Book,
        "9" => ComputerProgram,
        "10" => ConferenceProceeding,
        "12" => WebPage,
        "13" => Document,
        "17" => JournalArticle,
        "19" => MagazineArticle,
        "23" => NewspaperArticle,
        "25" => Patent,
        "27" => Report,
        "28" => EditedBook,
        "32" => Thesis,
        "43" => ElectronicArticle,
        "44" => ElectronicBook,
        "47" => ConferencePaper,
        "60" => ElectronicBookSection,
        _ => Other,
    }
}
