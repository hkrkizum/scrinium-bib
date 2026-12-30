//! Preserve the expected bytes of a lost PDF without retaining a usable path.
//! The original schema requires both path and digest to be NULL for unresolved
//! files. This optional table is created only in a private restore image.
use crate::{Result, StorageError};
use rusqlite::{Connection, OptionalExtension, Transaction, params};

const SCHEMA: &str = "CREATE TABLE scrinium_missing_pdf (
    attachment_id INTEGER PRIMARY KEY REFERENCES attachments(id) ON DELETE CASCADE,
    expected_sha256 TEXT NOT NULL CHECK(length(expected_sha256)=64
        AND expected_sha256 NOT GLOB '*[^0-9a-fA-F]*')
) STRICT";

pub(super) fn installed(db: &Connection) -> Result<bool> {
    let sql: Option<String> = db
        .prepare_cached(
            "SELECT sql FROM sqlite_schema WHERE name='scrinium_missing_pdf' COLLATE NOCASE",
        )?
        .query_row([], |r| r.get(0))
        .optional()?;
    match sql.as_deref() {
        None => Ok(false),
        Some(SCHEMA) => Ok(true),
        Some(_) => Err(StorageError::InvalidField("missing PDF schema")),
    }
}

// All callers use the same alias. Keep the original query plan on libraries
// with no recovery evidence, and never expose a missing file as a usable path.
pub(crate) fn digest_column(db: &Connection) -> Result<&'static str> {
    if installed(db)? {
        Ok(
            "coalesce(a.sha256, (SELECT expected_sha256 FROM scrinium_missing_pdf WHERE attachment_id=a.id))",
        )
    } else {
        Ok("a.sha256")
    }
}

pub(crate) fn remember(tx: &Transaction<'_>, id: i64, digest: &str) -> Result<()> {
    if !installed(tx)? {
        tx.execute_batch(SCHEMA)?;
    }
    tx.prepare_cached(
        "INSERT INTO scrinium_missing_pdf VALUES (?1,?2)
         ON CONFLICT(attachment_id) DO UPDATE SET expected_sha256=excluded.expected_sha256",
    )?
    .execute(params![id, digest])?;
    Ok(())
}

pub(crate) fn forget(tx: &Transaction<'_>, id: i64) -> Result<()> {
    if installed(tx)? {
        tx.prepare_cached("DELETE FROM scrinium_missing_pdf WHERE attachment_id=?1")?
            .execute([id])?;
    }
    Ok(())
}
