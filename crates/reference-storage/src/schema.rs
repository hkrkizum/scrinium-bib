//! Read-only database integrity and optional table checks.
use crate::{Result, StorageError};
use rusqlite::{Connection, OptionalExtension, Transaction};

pub(super) fn check_integrity(tx: &Transaction<'_>) -> Result<()> {
    let status: String = tx.pragma_query_value(None, "quick_check", |row| row.get(0))?;
    if status != "ok" || tx.prepare("PRAGMA foreign_key_check")?.exists([])? {
        return Err(StorageError::InvalidField("library integrity"));
    }
    Ok(())
}

// Missing feature tables are installed on demand. Never interpret a
// differently shaped object under the same name as consent to replace it.
pub(super) fn optional_table(
    db: &Connection,
    name: &str,
    expected: &str,
    invalid: StorageError,
) -> Result<bool> {
    let sql: Option<String> = db
        .prepare_cached("SELECT sql FROM sqlite_schema WHERE name=?1 COLLATE NOCASE")?
        .query_row([name], |row| row.get(0))
        .optional()?;
    match sql.as_deref() {
        None => Ok(false),
        Some(actual) if actual == expected => Ok(true),
        Some(_) => Err(invalid),
    }
}
