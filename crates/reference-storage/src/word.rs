//! A library-scoped opaque ID. Only explicit Word setup writes this extension.
//! Kept in SQLite so relocation and backup/restore preserve document bindings.

use crate::{Result, SqliteStore, StorageError, migration, writers};
use rusqlite::{Connection, OpenFlags, Transaction};
use std::path::Path;

impl SqliteStore {
    /// Bind an existing current library without creating or upgrading a database.
    pub fn bind_word(path: &Path) -> Result<String> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let tx = writers::foreground(&mut db)?;
        migration::check_preview(&tx)?;
        if !tx
            .prepare("SELECT 1 FROM sqlite_schema WHERE name='word_identity' COLLATE NOCASE")?
            .exists([])?
        {
            tx.execute_batch(
                "CREATE TABLE word_identity(
                singleton INTEGER PRIMARY KEY CHECK(singleton=1),
                identity TEXT NOT NULL CHECK(length(identity)=32)
            ) STRICT;
            INSERT INTO word_identity VALUES (1, lower(hex(randomblob(16))));",
            )?;
        }
        let id = identity(&tx)?;
        tx.commit()?;
        Ok(id)
    }

    /// Verify the selected file still belongs to this Word binding, read-only.
    pub fn word_identity(path: &Path) -> Result<String> {
        let mut db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        db.pragma_update(None, "trusted_schema", false)?;
        let tx = db.transaction()?;
        migration::check_preview(&tx)?;
        identity(&tx)
    }
}

fn identity(db: &Transaction<'_>) -> Result<String> {
    let id: String = db.query_row(
        "SELECT identity FROM word_identity WHERE singleton=1 AND
        (SELECT count(*) FROM word_identity)=1 AND
        (SELECT type FROM sqlite_schema WHERE name='word_identity')='table'",
        [],
        |r| r.get(0),
    )?;
    if id.len() != 32 || !id.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(StorageError::InvalidField("invalid Word library identity"));
    }
    Ok(id)
}
