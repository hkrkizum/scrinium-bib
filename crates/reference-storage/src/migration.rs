use std::{io::ErrorKind, path::Path};

use rusqlite::{
    Connection, MAIN_DB, OpenFlags, OptionalExtension, Transaction, backup::NO_PROGRESS,
};
use tempfile::NamedTempFile;

use crate::{Result, SqliteStore, StorageError, index, schema::check_integrity};

const APPLICATION_ID: i32 = i32::from_be_bytes(*b"SBIB");
// Never edit historical steps. Validate against their cumulative definitions.
const SCHEMA_STEPS: &[&str] = &[
    include_str!("schema.sql"),
    include_str!("labels.sql"),
    include_str!("trash.sql"),
    include_str!("work_details.sql"),
    include_str!("work_metadata.sql"),
    index::SCHEMA,
    include_str!("attachments.sql"),
    include_str!("transfer.sql"),
    include_str!("citation_ids.sql"),
    include_str!("research.sql"),
    include_str!("worksheet.sql"),
    include_str!("pdf_index.sql"),
    include_str!("evidence.sql"),
    include_str!("review.sql"),
    include_str!("appraisal.sql"),
    include_str!("analysis_views.sql"),
    include_str!("observation_revisions.sql"),
];
const SCHEMA_VERSION: i32 = SCHEMA_STEPS.len() as i32;

/// Run under the same immediate transaction as the write or initial open.
/// Only the initial open may initialize or upgrade a library.
pub(super) fn check_schema(tx: &Transaction<'_>, initialize: bool) -> Result<()> {
    let version = tx.pragma_query_value(None, "user_version", |row| row.get(0))?;
    let app = tx.pragma_query_value(None, "application_id", |row| row.get(0))?;
    match (app, version) {
        (APPLICATION_ID, SCHEMA_VERSION) => {
            if initialize || !index::same_schema(tx)? {
                let missing = validate(tx, version)?;
                if initialize {
                    crate::lineage::initialize(tx)?;
                }
                if missing || !index::aligned(tx)? {
                    index::rebuild(tx)?;
                } else {
                    crate::sort_keys::ensure_indexes(tx)?;
                    index::remember_schema(tx)?;
                }
            }
            return Ok(());
        }
        (APPLICATION_ID, 1..SCHEMA_VERSION) if initialize => {
            let missing = validate(tx, version)?;
            check_integrity(tx)?;
            backup(tx, version)?;
            // A complete index can still use an earlier normalization rule.
            // Earlier schemas without search get a fresh index in the loop below.
            let has_index = SCHEMA_STEPS[..version as usize].contains(&index::SCHEMA);
            if missing || (has_index && !index::aligned(tx)?) {
                index::rebuild(tx)?;
            }
        }
        (0, 0) if initialize && !tx.prepare("SELECT 1 FROM sqlite_schema")?.exists([])? => {
            tx.pragma_update(None, "application_id", APPLICATION_ID)?;
        }
        _ => return Err(StorageError::UnsupportedSchema(version)),
    }
    for step in SCHEMA_STEPS.iter().skip(version as usize) {
        if *step == index::SCHEMA {
            index::create(tx)?;
        } else {
            tx.execute_batch(step)?;
        }
    }
    crate::sort_keys::ensure_indexes(tx)?;
    crate::lineage::initialize(tx)?;
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    index::remember_schema(tx)?;
    Ok(())
}

// Validate the schema on this same snapshot before synchronizing or
// repairing derived search data, including after out-of-band writes.
pub(super) fn sync_index(tx: &Transaction<'_>) -> Result<()> {
    check_schema(tx, false)?;
    index::sync(tx)
}

impl SqliteStore {
    /// Verify the complete normalized projection and FTS postings. Repair only
    /// derived data, returning true if the search structures were rebuilt.
    pub fn verify_search_index(&mut self) -> Result<bool> {
        let tx = self
            .db
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let before: i64 = tx.pragma_query_value(None, "schema_version", |r| r.get(0))?;
        sync_index(&tx)?;
        if !index::consistent(&tx)? {
            index::rebuild(&tx)?;
            if !index::consistent(&tx)? {
                return Err(StorageError::InvalidField("search index"));
            }
        }
        check_integrity(&tx)?;
        let after: i64 = tx.pragma_query_value(None, "schema_version", |r| r.get(0))?;
        tx.commit()?;
        Ok(before != after)
    }
}

// Let SQLite parse the migration scripts, including multi-statement triggers
// and FTS shadow tables. Compare the shipped definitions, allowing CRLF.
fn validate(db: &Connection, version: i32) -> Result<bool> {
    let mut missing = false;
    let expected = Connection::open_in_memory()?;
    for step in SCHEMA_STEPS.iter().take(version as usize) {
        expected.execute_batch(step)?;
    }
    let mut lookup = db.prepare("SELECT sql FROM sqlite_schema WHERE name = ?1")?;
    let mut schema =
        expected.prepare("SELECT name, sql FROM sqlite_schema WHERE sql IS NOT NULL")?;
    let mut rows = schema.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let definition: String = row.get(1)?;
        let actual: Option<String> = lookup.query_row([&name], |r| r.get(0)).optional()?;
        match actual {
            Some(sql) if sql.split_whitespace().eq(definition.split_whitespace()) => {}
            // A missing derived object is recoverable. Never drop an unfamiliar
            // table occupying the same name or replace missing source tables.
            None if name.starts_with("search_") => missing = true,
            _ => return Err(StorageError::UnsupportedSchema(version)),
        }
    }
    Ok(missing)
}

pub(super) fn check_reader(db: &Connection) -> Result<()> {
    let (app, version): (i32, i32) = db.query_row(
        "SELECT application_id, user_version FROM pragma_application_id, pragma_user_version",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if app != APPLICATION_ID || version != SCHEMA_VERSION {
        return Err(StorageError::UnsupportedSchema(version));
    }
    Ok(())
}

// A preview must not repair or migrate the source, even temporarily.
pub(super) fn check_preview(tx: &Transaction<'_>) -> Result<()> {
    let version = tx.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))?;
    let app = tx.pragma_query_value(None, "application_id", |row| row.get::<_, i32>(0))?;
    if app != APPLICATION_ID || version != SCHEMA_VERSION {
        return Err(StorageError::UnsupportedSchema(version));
    }
    if validate(tx, version)?
        || !index::aligned(tx)?
        || tx.prepare("SELECT 1 FROM search_dirty")?.exists([])?
    {
        return Err(StorageError::InvalidField("stale search index"));
    }
    Ok(())
}

// A snapshot has no write connection or cached schema cookie. Earlier
// snapshots can be migrated after restoration through the normal open path.
pub(super) fn verify_snapshot(tx: &Transaction<'_>) -> Result<()> {
    let version = tx.pragma_query_value(None, "user_version", |row| row.get::<_, i32>(0))?;
    let app = tx.pragma_query_value(None, "application_id", |row| row.get::<_, i32>(0))?;
    if app != APPLICATION_ID || !(7..=SCHEMA_VERSION).contains(&version) {
        return Err(StorageError::UnsupportedSchema(version));
    }
    // Missing derived objects will be regenerated when the library opens.
    validate(tx, version)?;
    check_integrity(tx)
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
