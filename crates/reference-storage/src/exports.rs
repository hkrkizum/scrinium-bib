//! Optional local identity for tracked bibliography outputs. The device
//! registry holds the permissions and paths. This table contains neither.
use crate::{Result, SqliteStore, StorageError, index, migration, writers};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::path::Path;

const SCHEMA: &str = "CREATE TABLE scrinium_export_instance (
    slot INTEGER PRIMARY KEY CHECK(slot = 1),
    token BLOB NOT NULL CHECK(length(token) = 16)
) STRICT";

fn installed(db: &Connection) -> Result<bool> {
    let sql: Option<String> = db
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name = 'scrinium_export_instance'",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match sql.as_deref() {
        None => Ok(false),
        Some(SCHEMA) => Ok(true),
        Some(_) => Err(StorageError::InvalidField("export identity schema")),
    }
}

fn token(db: &Connection) -> Result<String> {
    Ok(db.query_row(
        "SELECT hex(token) FROM scrinium_export_instance WHERE slot = 1 AND length(token) = 16",
        [],
        |row| row.get(0),
    )?)
}

impl SqliteStore {
    /// Assign a stable local identity only on explicit export registration.
    pub fn enable_tracked_exports(path: &Path) -> Result<String> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.pragma_update(None, "trusted_schema", false)?;
        index::register_functions(&db)?;
        let tx = writers::foreground(&mut db)?;
        migration::check_preview(&tx)?;
        if !installed(&tx)? {
            tx.execute_batch(SCHEMA)?;
            tx.execute(
                "INSERT INTO scrinium_export_instance VALUES (1, randomblob(16))",
                [],
            )?;
        }
        let id = token(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    /// Check an existing binding without initializing a replacement library.
    pub fn export_identity(path: &Path) -> Result<String> {
        Self::optional_export_identity(path)?.ok_or(StorageError::InvalidField("export identity"))
    }

    /// An unbound library (including a restored backup) may be opened for
    /// copy-only use. A malformed binding or failed read remains an error.
    pub fn optional_export_identity(path: &Path) -> Result<Option<String>> {
        let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.pragma_update(None, "trusted_schema", false)?;
        if !installed(&db)? {
            return Ok(None);
        }
        token(&db).map(Some)
    }
}

// Only called on the private copy, before computing the archive fingerprint.
pub(super) fn detach_snapshot(db: &Connection) -> Result<()> {
    if installed(db)? {
        db.pragma_update(None, "trusted_schema", false)?;
        db.execute("DROP TABLE scrinium_export_instance", [])?;
    }
    Ok(())
}
