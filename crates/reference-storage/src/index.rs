//! Persistent, rebuildable search data. Originals stay untouched.

use rusqlite::{Connection, Transaction, functions::FunctionFlags};
use unicode_normalization::UnicodeNormalization;

use crate::Result;

pub(super) const SCHEMA: &str = include_str!("search_index.sql");
// Bump when normalization rules change, independently of the source schema.
const REVISION: i64 = 1;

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
const SOURCE: &str = "
    SELECT w.id, search_text(w.title),
           (SELECT group_concat(search_author(coalesce(a.organization, a.family || ' ' || a.given_name)), char(10) ORDER BY a.position)
            FROM authors a WHERE a.work_id = w.id),
           search_text(w.container_title), search_text(d.abstract_text),
           search_doi(w.doi), search_pmid(d.pmid)
    FROM works w LEFT JOIN work_details d ON d.work_id = w.id";

// The queue is populated by persistent triggers using no connection-specific
// functions. Coalesce author and detail edits before normalizing the work.
pub(super) fn flush(tx: &Transaction<'_>) -> rusqlite::Result<()> {
    tx.prepare_cached("DELETE FROM search_index WHERE id IN (SELECT id FROM search_dirty)")?
        .execute([])?;
    tx.prepare_cached(&format!(
        "INSERT INTO search_index {SOURCE}
        WHERE w.id IN (SELECT id FROM search_dirty)"
    ))?
    .execute([])?;
    tx.prepare_cached("DELETE FROM search_dirty")?.execute([])?;
    Ok(())
}

pub(super) fn create(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(SCHEMA)?;
    tx.execute(
        &format!("INSERT INTO search_index {SOURCE} ORDER BY w.id"),
        [],
    )?;
    tx.execute("DELETE FROM search_dirty", [])?;
    tx.execute("INSERT INTO search_state VALUES (1, ?1)", [REVISION])?;
    Ok(())
}

pub(super) fn rebuild(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(include_str!("drop_index.sql"))?;
    create(tx)
}

// Reconcile writes committed by a plain SQLite connection on this snapshot.
pub(super) fn sync(tx: &Transaction<'_>) -> Result<()> {
    if !tx
        .prepare_cached("SELECT 1 FROM search_state WHERE revision = ?1")?
        .exists([REVISION])?
    {
        crate::check_schema(tx, false)?;
        rebuild(tx)?;
    } else if tx
        .prepare_cached("SELECT 1 FROM search_dirty")?
        .exists([])?
    {
        crate::check_schema(tx, false)?;
        flush(tx)?;
    }
    Ok(())
}
