//! Templates name new works and visible PDF labels. They are never file paths.
use reference_application::{Library, ReferenceStore, RegistrationError};
use reference_domain::{Author, Bibliography, Reference, ReferenceId};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use crate::StorageError;

enum Part<'a> {
    Literal(&'a str),
    Field(&'a str),
}

fn allowed(ch: char, pdf: bool) -> bool {
    ch.is_alphanumeric() || matches!(ch, '-' | '_' | '.') || (pdf && matches!(ch, ' ' | '(' | ')'))
}

fn parse(mut text: &str, pdf: bool) -> Option<Vec<Part<'_>>> {
    if text.len() > 128 || text.contains("..") {
        return None;
    }
    let mut parts = Vec::new();
    while let Some((literal, rest)) = text.split_once('{') {
        let (field, tail) = rest.split_once('}')?;
        let known = matches!(
            field,
            "author" | "year" | "title" | "titleword" | "journal" | "doi" | "pmid"
        ) || (pdf && matches!(field, "original" | "key"));
        if !known || !literal.chars().all(|ch| allowed(ch, pdf)) {
            return None;
        }
        parts.push(Part::Literal(literal));
        parts.push(Part::Field(field));
        text = tail;
    }
    if parts.is_empty() || !text.chars().all(|ch| allowed(ch, pdf)) {
        return None;
    }
    parts.push(Part::Literal(text));
    Some(parts)
}

/// Check a key rule without a database or a sample bibliography.
pub fn valid_key_template(template: &str) -> bool {
    parse(template, false).is_some()
}

/// PDF rules additionally accept the citation key and original filename stem.
pub fn valid_pdf_template(template: &str) -> bool {
    parse(template, true).is_some()
}

fn strip_pdf(text: &str) -> &str {
    text.rsplit_once('.')
        .filter(|(_, ext)| ext.eq_ignore_ascii_case("pdf"))
        .map_or(text, |(stem, _)| stem)
}

fn render(template: &str, work: &Bibliography, file: Option<(&str, &str)>) -> Option<String> {
    let pdf = file.is_some();
    let author = work
        .authors
        .first()
        .map(|author| match author {
            Author::Person { family, given } => {
                if family.trim().is_empty() {
                    given
                } else {
                    family
                }
            }
            Author::Organization(name) => name,
        })
        .map(String::as_str)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or("anon");
    let year = work.year.map(|year| year.to_string());
    let mut out = String::new();
    let mut separator = false;
    // Keep spare bytes for a numeric suffix and extension even on UTF-8 filesystems.
    let limit = if pdf { 180 } else { 96 };
    'parts: for part in parse(template, pdf)? {
        let value = match part {
            Part::Literal(text) => text,
            Part::Field("author") => author,
            Part::Field("year") => year.as_deref().unwrap_or("nd"),
            Part::Field("title") => &work.title,
            Part::Field("titleword") => work
                .title
                .split(|ch: char| !ch.is_alphanumeric())
                .find(|part| !part.is_empty())
                .unwrap_or("untitled"),
            Part::Field("journal") => work.container_title.as_deref().unwrap_or_default(),
            Part::Field("doi") => work.doi.as_deref().unwrap_or_default(),
            Part::Field("pmid") => work.pmid.as_deref().unwrap_or_default(),
            Part::Field("key") => file?.0,
            Part::Field("original") => strip_pdf(file?.1),
            Part::Field(_) => return None,
        };
        for ch in value.nfkc() {
            if !allowed(ch, pdf) || (ch == '.' && out.ends_with('.')) {
                separator = true;
                continue;
            }
            if out.len() + ch.len_utf8() + usize::from(separator) > limit {
                break 'parts;
            }
            if separator && !out.is_empty() && !out.ends_with('-') && ch != '-' {
                out.push('-');
            }
            separator = false;
            out.push(ch);
        }
    }
    let stem = out.trim_matches([' ', '.', '-']);
    Some(if stem.is_empty() { "ref" } else { stem }.into())
}

/// Render an unreserved key for preview. Existing or supplied keys are never reformatted.
pub fn key_stem(template: &str, work: &Bibliography) -> Option<String> {
    key_parts(template, work).map(|(stem, _)| stem)
}

// Keep the readable ASCII portion of a non-portable template. Kanji do not have a
// unique reading. The digest distinguishes different spellings, while the
// existing reservation loop still resolves equal stems and hash collisions.
pub(super) fn key_parts(template: &str, work: &Bibliography) -> Option<(String, char)> {
    let stem = render(template, work, None)?;
    if reference_domain::portable_citation_key(&stem) {
        // A reserved prefix by itself (e.g. "fig") is valid, but "fig-2" is not.
        let separator = if reference_domain::valid_quarto_key(&format!("{stem}-2")) {
            '-'
        } else {
            'n'
        };
        return Some((stem, separator));
    }
    let readable: String = stem
        .nfkd()
        .filter(char::is_ascii_alphanumeric)
        .take(82)
        .collect();
    let hash: String = Sha256::digest(stem.as_bytes())
        .iter()
        .take(5)
        .map(|b| format!("{b:02x}"))
        .collect();
    Some((format!("ref{readable}x{hash}"), 'n'))
}

pub(super) fn candidate(stem: &str, separator: char, number: u64) -> String {
    if number == 1 {
        stem.to_owned()
    } else {
        format!("{stem}{separator}{number}")
    }
}

/// Register an explicit key exactly as supplied. For an empty key, reserve a
/// generated candidate using the same atomic insertion as a manual key.
pub fn register<S: ReferenceStore>(
    library: &mut Library<S>,
    key: &str,
    work: &Bibliography,
    template: &str,
) -> Result<ReferenceId, RegistrationError<S::Error>> {
    if !key.is_empty() {
        return library.register(key, work);
    }
    let (stem, separator) =
        key_parts(template, work).ok_or(RegistrationError::InvalidCitationKey)?;
    for number in 1..=u64::MAX {
        match library.register(&candidate(&stem, separator, number), work) {
            Err(RegistrationError::DuplicateCitationKey) => continue,
            result => return result,
        }
    }
    Err(RegistrationError::DuplicateCitationKey)
}

/// Return a portable display name, independent of the internal managed file token.
pub fn pdf_name(template: &str, reference: &Reference, original: &str) -> Option<String> {
    let label = render(
        template,
        &reference.bibliography,
        Some((reference.citation_key.as_str(), original)),
    )?;
    let stem = strip_pdf(&label).trim_matches([' ', '.', '-']);
    let stem = if stem.is_empty() { "document" } else { stem };
    let base = stem.split('.').next()?.trim_end().to_ascii_uppercase();
    let reserved = matches!(base.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ["LPT", "COM"].iter().any(|prefix| {
            base.strip_prefix(prefix)
                .is_some_and(|n| n.len() == 1 && n.as_bytes()[0].is_ascii_digit())
        });
    Some(format!("{}{stem}.pdf", if reserved { "_" } else { "" }))
}

pub(super) fn available_pdf_name(
    tx: &rusqlite::Transaction<'_>,
    work: ReferenceId,
    template: &str,
    original: &str,
) -> crate::Result<String> {
    let reference = crate::records::read_records(tx, "WHERE w.id=?1", "w.id", [work.0])?
        .pop()
        .ok_or(StorageError::Attachment)?;
    let name = pdf_name(template, &reference, original)
        .ok_or(StorageError::InvalidField("PDF naming template"))?;
    let stem = strip_pdf(&name);
    // Reserve the label inside the attachment write transaction. SQLite's
    // built-in case folding is ASCII-only. Use our Unicode normalizer when
    // the non-ASCII part of a name can change case.
    let unicode_case = stem
        .chars()
        .any(|ch| !ch.is_ascii() && (ch.is_uppercase() || ch.is_lowercase()));
    let sql = if unicode_case {
        "SELECT search_text(name) FROM attachments WHERE search_text(name) LIKE ?1"
    } else {
        "SELECT lower(name) FROM attachments WHERE name LIKE ?1"
    };
    let normalized = reference_application::identifiers::normalized(stem);
    // '_' may match extra rows in LIKE. Only an exact name can block a slot.
    let taken = tx
        .prepare_cached(sql)?
        .query_map([format!("{normalized}%")], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<std::collections::HashSet<_>>>()?;
    for number in 1..=u64::MAX {
        if !taken.contains(&format!("{}.pdf", candidate(&normalized, '-', number))) {
            return Ok(format!("{}.pdf", candidate(stem, '-', number)));
        }
    }
    Err(StorageError::Attachment)
}
