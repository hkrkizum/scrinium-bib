//! Reserve a unique PDF label within the attachment write transaction.
use crate::StorageError;
use reference_application::naming::candidate;
use reference_domain::ReferenceId;

// Keep existing public callers on the application rules.
pub use reference_application::naming::{
    key_stem, pdf_name, register, valid_key_template, valid_pdf_template,
};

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
    let stem = name.strip_suffix(".pdf").ok_or(StorageError::Attachment)?;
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
