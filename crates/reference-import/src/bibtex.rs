mod reader;

use crate::bibtex::reader::Reader;
use crate::record::{FieldsExt, ImportedRecord, ParseError, person};
use reference_domain::{Author, ReferenceKind};
use unicode_normalization::char::compose;

pub(super) fn parse(text: &str) -> Result<Vec<ImportedRecord>, ParseError> {
    let mut rows = Vec::new();
    let mut reader = Reader::new(text);
    loop {
        reader.skip();
        let start = reader.rest;
        if start.is_empty() {
            return Ok(rows);
        }
        reader.require('@')?;
        let name = reader.word()?;
        let close = if reader.take('{') {
            '}'
        } else {
            reader.require('(')?;
            ')'
        };
        let code = name.to_ascii_lowercase();
        match code.as_str() {
            "comment" | "preamble" => {
                reader.delimited(close)?;
                continue;
            }
            "string" => {
                let key = reader.word()?.to_ascii_lowercase();
                let value = reader.value(None)?;
                reader.take(',');
                reader.require(close)?;
                reader.strings.insert(key, value);
                continue;
            }
            _ => {}
        }
        let key = reader.word()?;
        let mut row = ImportedRecord::new("", kind(&code));
        row.key = Some(key.into());
        row.source_id = row.key.clone();
        row.field("source-type", name);
        if row.work.kind == ReferenceKind::Other {
            row.warn("Check source type");
        }
        while !reader.take(close) {
            reader.require(',')?;
            if reader.take(close) {
                break;
            }
            let field = reader.word()?;
            let value = reader.value(Some(&mut row.string_bindings))?;
            assign(&mut row, field, value.trim());
        }
        row.raw = start[..start.len() - reader.rest.len()].into();
        rows.push(row);
    }
}

fn kind(code: &str) -> ReferenceKind {
    use reference_domain::ReferenceKind::*;
    match code {
        "article" => JournalArticle,
        "book" => Book,
        "inbook" | "incollection" => Chapter,
        "conference" | "inproceedings" => ConferencePaper,
        "proceedings" => ConferenceProceeding,
        "techreport" | "report" => Report,
        "mastersthesis" | "phdthesis" | "thesis" => Thesis,
        "dataset" => Dataset,
        "online" | "electronic" | "www" => WebPage,
        "software" => ComputerProgram,
        "unpublished" => UnpublishedWork,
        "patent" => Patent,
        "misc" => Document,
        "booklet" => Pamphlet,
        _ => Other,
    }
}

fn assign(row: &mut ImportedRecord, name: &str, raw: &str) {
    let key = name.to_ascii_lowercase();
    if key == "file" {
        row.attachments.extend(
            raw.split(';')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(String::from),
        );
        return;
    }
    if matches!(key.as_str(), "author" | "editor" | "translator") {
        for part in names(raw) {
            let value = decode(row, part);
            if key != "author" {
                row.field(&key, &value);
            } else if is_group(part) {
                row.work.authors.push(Author::Organization(value));
            } else if !value.contains(',')
                && let Some((given, family)) = value.rsplit_once(char::is_whitespace)
            {
                row.work.authors.push(Author::Person {
                    family: family.into(),
                    given: given.trim().into(),
                });
            } else {
                row.work.authors.push(person(&value));
            }
        }
        return;
    }
    // Pandoc and Biber treat these as verbatim fields. In particular,
    // a literal tilde is part of the path, not TeX nonbreaking space.
    let value = if matches!(key.as_str(), "doi" | "url") {
        raw.to_owned()
    } else {
        decode(row, raw)
    };
    let v = value.as_str();
    match key.as_str() {
        "title" => row.work.title = value,
        "journal" | "journaltitle" | "booktitle" => row.work.container_title = Some(value),
        "doi" => row.doi(v),
        "pmid" => row.pmid(v),
        "abstract" => row.work.abstract_text = Some(value),
        "year" | "date" => row.date(v),
        "keywords" => {
            for term in v.split([',', ';']).map(str::trim).filter(|s| !s.is_empty()) {
                row.field("keyword", term);
            }
        }
        "number" if row.work.kind == ReferenceKind::Report => row.field("report-number", v),
        "number" => row.field("issue", v),
        "eid" if row.work.kind == ReferenceKind::JournalArticle => row.field("article-number", v),
        "school" => row.field("university", v),
        "address" | "location" => row.field("place", v),
        "note" => row.field("notes", v),
        "annote" => row.field("research-notes", v),
        "urldate" => row.field("access-date", v),
        "volume" | "issue" | "publisher" | "organization" | "pages" | "month" | "series"
        | "edition" | "chapter" | "language" | "url" | "isbn" | "issn" | "pmcid"
        | "institution" | "version" | "arxiv" | "ssrn" | "scopus" => row.field(&key, v),
        _ => row.unmapped(name, v),
    }
}

// A single outer group protects the entire corporate name. Protected
// parts of a person's name, e.g. "{Smith}, {Jane}", are independent.
fn is_group(part: &str) -> bool {
    let Some(inner) = part.strip_prefix('{') else {
        return false;
    };
    let mut reader = Reader::new(inner);
    reader.delimited('}').is_ok() && reader.rest.is_empty()
}

// Split only top-level "and" tokens. Braces may protect a corporate name.
fn names(input: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    let mut escaped = false;
    for (i, ch) in input.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            'a' | 'A'
                if depth == 0
                    && i > start
                    && input[..i].ends_with(char::is_whitespace)
                    && input[i..]
                        .get(..3)
                        .is_some_and(|word| word.eq_ignore_ascii_case("and"))
                    && input[i + 3..].starts_with(char::is_whitespace) =>
            {
                out.push(input[start..i].trim());
                start = i + 3;
            }
            _ => {}
        }
    }
    if !input[start..].trim().is_empty() {
        out.push(input[start..].trim());
    }
    out
}

// Interpret common text accents only. Other commands remain literal, never executed.
fn decode(row: &mut ImportedRecord, input: &str) -> String {
    let mut out = String::new();
    let mut chars = input.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '{' | '}' => continue,
            '~' => out.push(' '),
            '\\' => {
                let Some(command) = chars.next() else {
                    out.push('\\');
                    break;
                };
                if "&%_$#{}\\".contains(command) {
                    out.push(command);
                    continue;
                }
                let accent = match command {
                    '\'' => Some('\u{301}'),
                    '"' => Some('\u{308}'),
                    '^' => Some('\u{302}'),
                    '~' => Some('\u{303}'),
                    '=' => Some('\u{304}'),
                    'c' => Some('\u{327}'),
                    'v' => Some('\u{30c}'),
                    'u' => Some('\u{306}'),
                    '.' => Some('\u{307}'),
                    'r' => Some('\u{30a}'),
                    '\u{60}' => Some('\u{300}'),
                    _ => None,
                };
                let mut trial = chars.clone();
                if let Some(mark) = accent
                    && let Some(base) = trial.find(|c| *c != '{')
                    && let Some(letter) = compose(base, mark)
                {
                    out.push(letter);
                    chars = trial;
                } else {
                    row.warn("Check TeX commands");
                    out.push('\\');
                    out.push(command);
                }
            }
            _ => out.push(ch),
        }
    }
    out
}
