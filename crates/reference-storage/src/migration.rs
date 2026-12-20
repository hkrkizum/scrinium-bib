use std::{io::ErrorKind, path::Path};

use rusqlite::{Connection, MAIN_DB, OpenFlags, Transaction, backup::NO_PROGRESS};
use tempfile::NamedTempFile;

use crate::{Result, StorageError};

const APPLICATION_ID: i32 = i32::from_be_bytes(*b"SBIB");
// Each version adds objects without changing the earlier definitions.
const SCHEMA_STEPS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("labels.sql"),
    include_str!("trash.sql"),
    include_str!("work_details.sql"),
    include_str!("work_metadata.sql"),
];
const SCHEMA_VERSION: i32 = SCHEMA_STEPS.len() as i32;

/// Run under the same immediate transaction as the write or initial open.
/// Only the initial open may initialize or upgrade a library.
pub(super) fn check_schema(tx: &Transaction<'_>, initialize: bool) -> Result<()> {
    let version = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let app = tx.pragma_query_value(None, "application_id", |row| row.get(0))?;
    match (app, version) {
        (APPLICATION_ID, SCHEMA_VERSION) => {
            if initialize {
                validate(tx, version)?;
            }
            return Ok(());
        }
        (APPLICATION_ID, 1..SCHEMA_VERSION) if initialize => {
            validate(tx, version)?;
            let status: String = tx.pragma_query_value(None, "quick_check", |row| row.get(0))?;
            if status != "ok" || tx.prepare("PRAGMA foreign_key_check")?.exists([])? {
                return Err(StorageError::UnsupportedSchema(version));
            }
            backup(tx, version)?;
        }
        (0, 0) if initialize && !tx.prepare("SELECT 1 FROM sqlite_schema")?.exists([])? => {
            tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        }
        _ => return Err(StorageError::UnsupportedSchema(version)),
    }
    for step in SCHEMA_STEPS.iter().skip(version as usize) {
        tx.execute_batch(step)?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    Ok(())
}

// Match the shipped table and index definitions, allowing CRLF and LF files.
// An application ID and version alone do not identify a usable library.
fn validate(db: &Connection, version: i32) -> Result<()> {
    let mut query = db.prepare("SELECT sql FROM sqlite_schema WHERE sql IS NOT NULL")?;
    let definitions = query
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for required in SCHEMA_STEPS
        .iter()
        .take(version as usize)
        .flat_map(|sql| sql.split(';'))
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if !definitions
            .iter()
            .any(|sql| sql.split_whitespace().eq(required.split_whitespace()))
        {
            return Err(StorageError::UnsupportedSchema(version));
        }
    }
    Ok(())
}

fn backup(tx: &Transaction<'_>, version: i32) -> Result<()> {
    let path = tx.path().ok_or(StorageError::TemporaryDatabase)?;
    let parent = Path::new(path)
        .parent()
        .ok_or(StorageError::TemporaryDatabase)?;
    let mut staged = NamedTempFile::new_in(parent)?;
    // SQLite cannot back up from a connection in a write transaction. A
    // separate reader sees the same committed state, including any WAL pages.
    let reader = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    reader.backup(MAIN_DB, staged.path(), NO_PROGRESS)?;
    staged.as_file().sync_all()?;

    // Follow-up attempts after a failed migration keep every earlier copy.
    'candidate: for number in 0..=u32::MAX {
        let candidate = if number == 0 {
            format!("{path}.v{version}.sqlite3")
        } else {
            format!("{path}.v{version}.{number}.sqlite3")
        };
        // Even a dangling link can later point at another database's journal.
        for suffix in ["-journal", "-wal", "-shm"] {
            match std::fs::symlink_metadata(format!("{candidate}{suffix}")) {
                Ok(_) => continue 'candidate,
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.into()),
            }
        }
        match staged.persist_noclobber(candidate) {
            Ok(_) => {
                #[cfg(unix)]
                std::fs::File::open(parent)?.sync_all()?;
                return Ok(());
            }
            Err(e) if e.error.kind() == ErrorKind::AlreadyExists => staged = e.file,
            Err(e) => return Err(e.error.into()),
        }
    }
    Err(std::io::Error::from(ErrorKind::AlreadyExists).into())
}
