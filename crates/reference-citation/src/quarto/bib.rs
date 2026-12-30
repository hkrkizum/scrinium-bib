//! Serialize only the shared, public CSL fields. Never pass an input value
//! through as TeX markup or a field name.
use super::format::Format;
use crate::Warning;
use reference_domain::{Reference, ReferenceKind as K};
use serde_json::{Map, Value};

fn entry_type(kind: K, modern: bool, warn: &mut impl FnMut(String)) -> &'static str {
    let fallback = match kind {
        K::JournalArticle | K::ElectronicArticle => return "article",
        K::Book | K::EditedBook | K::ElectronicBook => return "book",
        K::Chapter | K::ElectronicBookSection => return "incollection",
        K::ConferencePaper => return "inproceedings",
        K::ConferenceProceeding => return "proceedings",
        K::Report => return if modern { "report" } else { "techreport" },
        K::Manuscript | K::UnpublishedWork => return "unpublished",
        K::Thesis if modern => return "thesis",
        K::WebPage if modern => return "online",
        K::Patent if modern => return "patent",
        K::ComputerProgram if modern => return "software",
        K::Dataset if modern => return "dataset",
        K::Serial if modern => return "periodical",
        K::Dictionary | K::Encyclopedia if modern => return "reference",
        K::DictionaryEntry | K::EncyclopediaArticle if modern => return "inreference",
        K::MagazineArticle | K::NewspaperArticle => "article",
        K::Blog | K::BlogPost | K::OnlineDatabase | K::ForumPost | K::OnlineMultimedia
            if modern =>
        {
            "online"
        }
        K::Dictionary | K::Encyclopedia | K::ClassicalWork | K::AncientText => "book",
        K::DictionaryEntry | K::EncyclopediaArticle => "incollection",
        K::GovernmentDocument | K::WorkingPaper if modern => "report",
        K::GovernmentDocument | K::WorkingPaper => "techreport",
        // Do not invent a doctoral degree for an unspecified thesis.
        _ => "misc",
    };
    warn(format!("Approximate type: {fallback}"));
    fallback
}

fn escape(value: &str) -> String {
    let mut text = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '\\' => text.push_str(r"\textbackslash{}"),
            '^' => text.push_str(r"\textasciicircum{}"),
            '~' => text.push_str(r"\textasciitilde{}"),
            '%' | '#' | '&' | '_' | '{' | '}' | '$' => {
                text.push('\\');
                text.push(ch);
            }
            c if c.is_control() => text.push(' '),
            c => text.push(c),
        }
    }
    text
}

fn names(people: &[Value]) -> String {
    let part = |raw: &str| {
        let value = escape(raw);
        if raw.contains(',')
            || raw
                .to_ascii_lowercase()
                .split_whitespace()
                .any(|s| s == "and")
        {
            format!("{{{value}}}")
        } else {
            value
        }
    };
    people
        .iter()
        .map(|name| {
            if let Some(literal) = name["literal"].as_str() {
                return format!("{{{}}}", escape(literal));
            }
            let family = part(name["family"].as_str().unwrap_or_default());
            if let Some(given) = name["given"].as_str() {
                format!("{family}, {}", part(given))
            } else {
                family
            }
        })
        .collect::<Vec<_>>()
        .join(" and ")
}

fn put(out: &mut String, key: &str, value: &str) {
    out.push_str(",\n  ");
    out.push_str(key);
    out.push_str(" = {");
    out.push_str(value);
    out.push('}');
}

fn dates(
    out: &mut String,
    row: &mut Map<String, Value>,
    modern: bool,
    warn: &mut impl FnMut(String),
) {
    for (field, dest) in [
        ("issued", "date"),
        ("accessed", "urldate"),
        ("event-date", "eventdate"),
    ] {
        if !modern && field != "issued" {
            continue;
        }
        let Some(date) = row.remove(field) else {
            continue;
        };
        let Some(parts) = date["date-parts"][0].as_array() else {
            continue;
        };
        let mut numbers = parts.iter().filter_map(Value::as_i64);
        let Some(year) = numbers.next() else { continue };
        if modern {
            let mut iso = format!("{year:04}");
            for n in numbers {
                iso.push_str(&format!("-{n:02}"));
            }
            put(out, dest, &iso);
        } else {
            put(out, "year", &year.to_string());
            if let Some(month) = numbers.next() {
                put(out, "month", &month.to_string());
            }
            if numbers.next().is_some() {
                warn("Reduced publication date precision".into());
            }
        }
    }
}

pub(super) fn append(
    out: &mut String,
    format: Format,
    work: &Reference,
    key: &str,
    mut row: Map<String, Value>,
    warnings: &mut Vec<Warning>,
) {
    let mut warn = |message| {
        warnings.push(Warning {
            id: work.id,
            message,
        })
    };
    let modern = format == Format::BibLaTex;
    let kind = entry_type(work.bibliography.kind, modern, &mut warn);
    if !out.is_empty() {
        out.push('\n');
    }
    out.push_str(&format!("@{kind}{{{key}"));
    for key in ["author", "editor", "translator"] {
        if (key != "translator" || modern)
            && let Some(Value::Array(people)) = row.remove(key)
        {
            put(out, key, &names(&people));
        }
    }
    dates(out, &mut row, modern, &mut warn);
    let container = match kind {
        "article" if modern => "journaltitle",
        "article" => "journal",
        "incollection" | "inproceedings" | "inreference" => "booktitle",
        _ => "",
    };
    let publisher = match kind {
        "techreport" | "report" | "thesis" => "institution",
        _ => "publisher",
    };
    // Pandoc treats an article's number as its issue, even without pages.
    // Keep the e-locator in the distinct BibLaTeX field in both dialects.
    let number = if kind == "article" && row.contains_key("number") {
        warn(if modern {
            "BibLaTeX article number compatibility".into()
        } else {
            "BibTeX article number extension".into()
        });
        "eid"
    } else if row.contains_key("issue") {
        ""
    } else {
        "number"
    };
    for (field, dest) in [
        ("title", "title"),
        ("container-title", container),
        ("publisher", publisher),
        (
            "publisher-place",
            if modern { "location" } else { "address" },
        ),
        ("collection-title", "series"),
        ("volume", "volume"),
        ("issue", "number"),
        ("number", number),
        ("edition", "edition"),
        ("chapter-number", "chapter"),
        ("page", "pages"),
        ("language", "language"),
        ("ISSN", "issn"),
        ("ISBN", "isbn"),
    ] {
        if !dest.is_empty()
            && let Some(Value::String(value)) = row.remove(field)
        {
            let text = escape(&value);
            if matches!(field, "title" | "container-title") {
                // Preserve acronyms and scale names even with case-folding styles.
                put(out, dest, &format!("{{{text}}}"));
            } else {
                put(out, dest, &text);
            }
        }
    }
    if modern {
        for (field, dest) in [
            ("container-title-short", "shortjournal"),
            ("title-short", "shorttitle"),
            ("part-number", "part"),
            ("version", "version"),
            ("status", "pubstate"),
            ("event-title", "eventtitle"),
            ("event-place", "venue"),
            ("genre", "type"),
        ] {
            if let Some(Value::String(value)) = row.remove(field) {
                put(out, dest, &escape(&value));
            }
        }
    }
    for (field, dest) in [("DOI", "doi"), ("URL", "url")] {
        // Pandoc and Biber read these fields verbatim. Escaping underscores,
        // ampersands or percent signs here would change the link itself.
        if let Some(value) = row.get(field).and_then(Value::as_str)
            && !value.contains(['{', '}', '\\'])
            && !value.contains("^^")
        {
            put(out, dest, value);
            row.remove(field);
        }
    }
    if !row.is_empty() {
        warn(format!(
            "Omitted fields: {}",
            row.keys()
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    out.push_str("\n}\n");
}
