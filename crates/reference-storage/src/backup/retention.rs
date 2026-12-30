//! Separate the identity of a writable library from its location. A fresh
//! database, a restoration, or a copy at a new location cannot inherit the
//! right to delete generations. No paths or export permissions are stored.
use std::path::Path;

use crate::{Result, SqliteStore, StorageError::Snapshot};
use rusqlite::{Connection, OpenFlags, OptionalExtension, Transaction};

const SCHEMA: &str = "CREATE TABLE scrinium_backup_lineage (
    slot INTEGER PRIMARY KEY CHECK(slot = 1),
    token BLOB NOT NULL CHECK(length(token) = 16)
) STRICT";

fn installed(db: &Connection) -> Result<bool> {
    let sql: Option<String> = db
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name='scrinium_backup_lineage' COLLATE NOCASE",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match sql.as_deref() {
        None => Ok(false),
        Some(SCHEMA) => Ok(true),
        Some(_) => Err(Snapshot),
    }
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

fn read(image: &Path) -> Result<Option<String>> {
    let db = Connection::open_with_flags(image, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    db.pragma_update(None, "trusted_schema", false)?;
    existing(&db)
}

// Derive the identity from the coherent SQLite image, not a second read
// of the live library that may have been replaced during the snapshot.
pub(super) fn for_image(location: &Path, image: &Path) -> Result<String> {
    let lineage = read(image)?.ok_or(Snapshot)?;
    let path = SqliteStore::backup_identity(location)?;
    Ok(super::snapshot::hash(
        format!("{lineage}/{path}").as_bytes(),
    ))
}

pub(super) fn rescue_matches(
    live: &Path,
    copy: &Path,
    archive: &Path,
    expected: &str,
) -> Result<bool> {
    let actual = if read(archive)?.is_some() {
        for_image(live, copy)?
    } else {
        // Original v2 archives only recorded the canonical path. This
        // fallback is restricted to explicit recovery, never retention.
        SqliteStore::backup_identity(live)?
    };
    Ok(actual == expected)
}

impl SqliteStore {
    /// Identify this writable library's retention group at this location.
    /// Use only after opening the library, never to grant export access.
    pub fn retention_identity(path: &Path) -> Result<String> {
        for_image(path, path)
    }
}
