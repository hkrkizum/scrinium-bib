//! Connection-local, rebuildable search data. Originals stay untouched.

use rusqlite::{Connection, Transaction, functions::FunctionFlags};
use unicode_normalization::UnicodeNormalization;

use crate::Result;

pub(super) fn normalized(text: &str) -> String {
    text.nfkc().flat_map(char::to_lowercase).collect()
}

pub(super) fn trimmed(text: &str) -> String {
    normalized(text).trim().to_owned()
}

pub(super) fn doi(text: &str) -> String {
    let normalized = normalized(text);
    let value = normalized.trim();
    [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ]
    .into_iter()
    .find_map(|prefix| value.strip_prefix(prefix))
    .unwrap_or(value)
    .trim()
    .to_owned()
}

// The index separates individual authors with line breaks. Collapse whitespace
// inside names and queries so a match cannot span two authors.
pub(super) fn author(text: &str) -> String {
    normalized(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

pub(super) fn register_functions(db: &Connection) -> Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_DIRECTONLY;
    for (name, normalize) in [
        ("search_text", normalized as fn(&str) -> String),
        ("search_author", author),
        ("search_doi", doi),
        ("search_pmid", trimmed),
    ] {
        db.create_scalar_function(name, 1, flags, move |ctx| {
            Ok(ctx.get::<Option<String>>(0)?.as_deref().map(normalize))
        })?;
    }
    Ok(())
}

// Read the same stored form for new registrations, edits and rebuilds.
const INDEX_WORKS: &str = "
    INSERT OR REPLACE INTO temp.search_index
        (rowid, title, authors, container, summary, doi, pmid)
    SELECT w.id, search_text(w.title),
           (SELECT group_concat(search_author(coalesce(a.organization, a.family || ' ' || a.given_name)), char(10))
            FROM authors a WHERE a.work_id = w.id),
           search_text(w.container_title), search_text(d.abstract_text),
           search_doi(w.doi), search_pmid(d.pmid)
    FROM works w LEFT JOIN work_details d ON d.work_id = w.id";

/// Only update an existing row so an unindexed edit cannot skip pending registrations.
pub(super) fn update(tx: &Transaction<'_>, id: i64) -> Result<()> {
    if tx
        .prepare("SELECT 1 FROM temp.search_index WHERE rowid = ?1")?
        .exists([id])?
    {
        tx.execute(&format!("{INDEX_WORKS} WHERE w.id = ?1"), [id])?;
    }
    Ok(())
}

/// Other connections can change existing IDs. Changes on this connection
/// update existing rows during the write and append new rows on the next read.
pub(super) fn sync(tx: &Transaction<'_>, indexed_version: Option<i64>) -> Result<i64> {
    let version = tx.pragma_query_value(Some("main"), "data_version", |row| row.get(0))?;
    if indexed_version != Some(version) {
        tx.execute_batch(
            "DROP TABLE IF EXISTS temp.search_index;
             CREATE VIRTUAL TABLE temp.search_index USING fts5(
                title, authors, container, summary, doi, pmid,
                tokenize='trigram case_sensitive 1'
             )",
        )?;
    }
    tx.execute(
        &format!("{INDEX_WORKS}
            WHERE w.id > coalesce((SELECT rowid FROM temp.search_index ORDER BY rowid DESC LIMIT 1), 0)
            ORDER BY w.id"),
        [],
    )?;
    Ok(version)
}
