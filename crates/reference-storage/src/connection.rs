//! Initialize a persistent connection under the same writer lock as recovery.
use crate::{
    Result, SqliteStore, StorageError, attachments, index, migration::check_schema, writers,
};
use rusqlite::Connection;
use std::path::Path;

impl SqliteStore {
    /// Open or create a persistent library. Before upgrading the schema, save a
    /// recovery copy alongside the original without replacing older copies.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        Self::connect(Connection::open(path)?, true)
    }

    /// Open an existing library, allowing upgrades but never initialization.
    pub fn open_existing(path: impl AsRef<Path>) -> Result<Self> {
        Self::from_connection(Connection::open_with_flags(
            path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?)
    }

    pub(super) fn from_connection(db: Connection) -> Result<Self> {
        Self::connect(db, false)
    }

    fn connect(db: Connection, create: bool) -> Result<Self> {
        Self::connect_checked(db, create, |_| Ok(()))
    }

    pub(super) fn connect_checked(
        mut db: Connection,
        create: bool,
        check: impl FnOnce(&rusqlite::Transaction<'_>) -> Result<()>,
    ) -> Result<Self> {
        if db.path() == Some("") {
            return Err(StorageError::TemporaryDatabase);
        }
        db.pragma_update(None, "foreign_keys", true)?;
        index::register_functions(&db)?;
        let tx = writers::foreground(&mut db)?;
        check(&tx)?;
        if !create && tx.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))? == 0
        {
            return Err(StorageError::UnsupportedSchema(0));
        }
        check_schema(&tx, true)?;
        attachments::recover(&tx)?;
        tx.commit()?;
        Ok(Self { db })
    }
}
