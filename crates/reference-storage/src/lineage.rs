//! Separate the identity of a writable library from its location. A fresh
//! database, a restoration, or a copy at a new location cannot inherit the
//! right to delete generations. No paths or export permissions are stored.

use crate::{Result, StorageError::Snapshot};
use rusqlite::{Connection, Transaction};

const SCHEMA: &str = "CREATE TABLE scrinium_backup_lineage (
    slot INTEGER PRIMARY KEY CHECK(slot = 1),
    token BLOB NOT NULL CHECK(length(token) = 16)
) STRICT";

fn installed(db: &Connection) -> Result<bool> {
    crate::schema::optional_table(db, "scrinium_backup_lineage", SCHEMA, Snapshot)
}

fn token(db: &Connection) -> Result<String> {
    Ok(db.query_row(
        "SELECT hex(token) FROM scrinium_backup_lineage WHERE slot=1 AND length(token)=16
         AND (SELECT count(*) FROM scrinium_backup_lineage)=1",
        [],
        |row| row.get(0),
    )?)
}

// Only a validated writable open can enroll an old library. A malformed
// table is not evidence of ownership; do not silently regenerate its token.
pub(crate) fn initialize(tx: &Transaction<'_>) -> Result<()> {
    if installed(tx)? {
        token(tx)?;
    } else {
        tx.execute_batch(SCHEMA)?;
        tx.execute(
            "INSERT INTO scrinium_backup_lineage VALUES(1, randomblob(16))",
            [],
        )?;
    }
    Ok(())
}

// Restore is private and triggers have already been disabled. Old snapshots
// without a token are enrolled on the next writable open.
pub(super) fn fork(tx: &Transaction<'_>) -> Result<()> {
    if installed(tx)? {
        token(tx)?;
        tx.execute(
            "UPDATE scrinium_backup_lineage SET token=randomblob(16)",
            [],
        )?;
    }
    Ok(())
}

// Callers that already hold a snapshot must query that same connection.
pub(crate) fn existing(db: &Connection) -> Result<Option<String>> {
    installed(db)?.then(|| token(db)).transpose()
}
