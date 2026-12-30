//! Persistent, rebuildable search data. Originals stay untouched.

use reference_domain::Bibliography;
use rusqlite::{Connection, Transaction, functions::FunctionFlags};
use unicode_normalization::UnicodeNormalization;

use crate::{Result, SqliteStore, StorageError, check_schema, migration};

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

/// Return the same normalized identifiers used by exact search.
pub(crate) fn identifiers(work: &Bibliography) -> (String, String) {
    (
        doi(work.doi.as_deref().unwrap_or_default()),
        trimmed(work.pmid.as_deref().unwrap_or_default()),
    )
}

/// Any retained secondary identifier that contradicts its primary requires review.
pub(crate) fn contradictory(work: &Bibliography) -> bool {
    let (primary_doi, pmid) = identifiers(work);
    work.metadata.iter().any(|field| match field.name.as_str() {
        "doi" => doi(&field.value) != primary_doi,
        "pmid" => trimmed(&field.value) != pmid,
        _ => false,
    })
}

// The index separates individual authors with line breaks. Collapse whitespace
// inside names and queries so a match cannot span two authors.
pub(super) fn author(text: &str) -> String {
    normalized(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

// Keep original qualifiers (e.g. "(Electronic)") in the bibliography.
// Exact identifier comparisons ignore only presentation differences.
pub(super) fn number(text: &str) -> String {
    let token = trimmed(text);
    let value = token
        .strip_prefix("https://orcid.org/")
        .or_else(|| token.strip_prefix("http://orcid.org/"))
        .unwrap_or(&token);
    let digits = value.split_once('(').map_or(value, |(v, _)| v);
    digits
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect()
}

pub(super) fn register_functions(db: &Connection) -> Result<()> {
    let flags = FunctionFlags::SQLITE_UTF8
        | FunctionFlags::SQLITE_DETERMINISTIC
        | FunctionFlags::SQLITE_DIRECTONLY;
    crate::sort::register(db, flags)?;
    // SQLite's default trim only strips ASCII spaces. Keep blank checks
    // consistent with form input without changing stored/indexed text.
    db.create_scalar_function("search_blank", 1, flags, |ctx| {
        let text = ctx.get_raw(0).as_str_or_null()?;
        Ok(text.is_none_or(|s| s.trim().is_empty()))
    })?;
    for (name, normalize) in [
        ("search_text", normalized as fn(&str) -> String),
        ("search_field", trimmed),
        ("search_author", author),
        ("search_doi", doi),
        ("search_number", number),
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
    crate::sort::ensure_indexes(tx)?;
    tx.execute(
        &format!("INSERT INTO search_index {SOURCE} ORDER BY w.id"),
        [],
    )?;
    tx.execute("DELETE FROM search_dirty", [])?;
    tx.execute("INSERT INTO search_state VALUES (1, ?1)", [REVISION])?;
    Ok(())
}

// Keep only the schema cookie in memory. Ordinary commits do not change it.
// This detects triggers removed after a reader has already opened the file.
pub(super) fn remember_schema(tx: &Transaction<'_>) -> Result<()> {
    tx.execute_batch(
        "CREATE TEMP TABLE IF NOT EXISTS search_layout (cookie INTEGER);
         DELETE FROM temp.search_layout;
         INSERT INTO temp.search_layout SELECT schema_version FROM pragma_schema_version;",
    )?;
    Ok(())
}

pub(super) fn same_schema(tx: &Transaction<'_>) -> Result<bool> {
    Ok(tx
        .prepare_cached(
            "SELECT 1 FROM temp.search_layout, pragma_schema_version WHERE cookie = schema_version",
        )?
        .exists([])?)
}

fn current(tx: &Transaction<'_>) -> Result<bool> {
    Ok(tx
        .prepare_cached("SELECT 1 FROM search_state WHERE revision = ?1")?
        .exists([REVISION])?)
}

// Only use cheap b-tree counts on open. Full validation is explicitly requested.
pub(super) fn aligned(tx: &Transaction<'_>) -> Result<bool> {
    Ok(current(tx)?
        && tx
            .prepare(
                "SELECT 1 WHERE (SELECT count(*) FROM search_index) =
                        (SELECT count(*) FROM search_fts_docsize)",
            )?
            .exists([])?)
}

pub(super) fn rebuild(tx: &Transaction<'_>) -> Result<()> {
    // quick_check includes FTS structures. Remove only the disposable index
    // inside the transaction, then reject damaged sources before rebuilding.
    // Any failure rolls back the drops as well.
    tx.execute_batch(include_str!("drop_index.sql"))?;
    migration::check_integrity(tx)?;
    create(tx)?;
    remember_schema(tx)
}

// Reconcile writes committed by a plain SQLite connection on this snapshot.
pub(super) fn sync(tx: &Transaction<'_>) -> Result<()> {
    check_schema(tx, false)?;
    if !current(tx)? {
        rebuild(tx)?;
    } else if tx
        .prepare_cached("SELECT 1 FROM search_dirty")?
        .exists([])?
    {
        flush(tx)?;
    }
    Ok(())
}

fn consistent(tx: &Transaction<'_>) -> Result<bool> {
    // Compare NULL-safe values with the original data, then ask FTS5 to
    // validate the postings against their external content table (rank 1).
    if !aligned(tx)?
        || tx
            .prepare(&format!(
                "WITH source(id, title, authors, container, summary, doi, pmid) AS ({SOURCE})
         SELECT 1 FROM source s LEFT JOIN search_index i ON i.id = s.id
         WHERE (s.title, s.authors, s.container, s.summary, s.doi, s.pmid)
            IS NOT (i.title, i.authors, i.container, i.summary, i.doi, i.pmid)
         UNION ALL
         SELECT 1 FROM search_index i WHERE NOT EXISTS (SELECT 1 FROM works w WHERE w.id = i.id)"
            ))?
            .exists([])?
    {
        return Ok(false);
    }
    match tx.execute(
        "INSERT INTO search_fts(search_fts, rank) VALUES('integrity-check', 1)",
        [],
    ) {
        Ok(_) => Ok(true),
        Err(rusqlite::Error::SqliteFailure(err, _))
            if err.extended_code.get() == rusqlite::ffi::SQLITE_CORRUPT_VTAB =>
        {
            Ok(false)
        }
        Err(err) => Err(err.into()),
    }
}

impl SqliteStore {
    /// Verify the complete normalized projection and FTS postings. Repair only
    /// derived data, returning true if the search structures were rebuilt.
    pub fn verify_search_index(&mut self) -> Result<bool> {
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let before: i64 = tx.pragma_query_value(None, "schema_version", |r| r.get(0))?;
        sync(&tx)?;
        if !consistent(&tx)? {
            rebuild(&tx)?;
            if !consistent(&tx)? {
                return Err(StorageError::InvalidField("search index"));
            }
        }
        migration::check_integrity(&tx)?;
        let after: i64 = tx.pragma_query_value(None, "schema_version", |r| r.get(0))?;
        tx.commit()?;
        Ok(before != after)
    }
}
