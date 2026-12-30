//! Deletion receipts carry the approved digest through a crash or sharing
//! violation. A legacy path by itself never authorizes unlinking a file.
use super::{
    Invalid, Result, StorageError, Transaction, digest, local_entry, managed_dir, managed_path,
    remove_unused,
};
use rusqlite::{OptionalExtension, params};

const SCHEMA: &str = "CREATE TABLE scrinium_cleanup_digest (
    path TEXT PRIMARY KEY REFERENCES attachment_cleanup(path) ON DELETE CASCADE,
    sha256 TEXT NOT NULL CHECK(length(sha256)=64)
) STRICT";

fn installed(tx: &Transaction<'_>) -> Result<bool> {
    let schema: Option<String> = tx
        .query_row(
            "SELECT sql FROM sqlite_schema WHERE name='scrinium_cleanup_digest' COLLATE NOCASE",
            [],
            |row| row.get(0),
        )
        .optional()?;
    match schema.as_deref() {
        Some(SCHEMA) => Ok(true),
        None => Ok(false),
        _ => Err(Invalid),
    }
}

pub(super) fn queue(tx: &Transaction<'_>, attachment: i64) -> Result<()> {
    let Some((name, expected)) = tx.query_row(
        "SELECT path,sha256 FROM attachments WHERE id=?1 AND mode='managed' AND path IS NOT NULL",
        [attachment], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    ).optional()? else {
        return Ok(());
    };
    let path = managed_path(&managed_dir(tx)?, &name)?;
    let Some(meta) = local_entry(&path)? else {
        // Do not enqueue a missing path: a later file is not ours to remove.
        return Ok(());
    };
    if !meta.is_file() || digest(&path)? != expected {
        return Err(StorageError::AttachmentHashMismatch);
    }
    if !installed(tx)? {
        tx.execute_batch(SCHEMA)?;
    }
    tx.execute("INSERT INTO attachment_cleanup(path) VALUES(?1)", [&name])?;
    tx.execute(
        "INSERT INTO scrinium_cleanup_digest VALUES(?1,?2)",
        params![name, expected],
    )?;
    Ok(())
}

pub(crate) fn queue_work(tx: &Transaction<'_>, work: i64) -> Result<()> {
    let mut statement =
        tx.prepare("SELECT id FROM attachments WHERE work_id=?1 AND mode='managed'")?;
    let ids = statement
        .query_map([work], |row| row.get::<_, i64>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    drop(statement);
    for id in ids {
        queue(tx, id)?;
    }
    Ok(())
}

pub(super) fn cleanup(tx: &Transaction<'_>) -> Result<()> {
    let mut statement = tx.prepare(if installed(tx)? {
        "SELECT c.path,d.sha256 FROM attachment_cleanup c LEFT JOIN scrinium_cleanup_digest d USING(path)"
    } else {
        "SELECT path,NULL FROM attachment_cleanup"
    })?;
    let jobs = statement
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (name, expected) in jobs {
        if remove_unused(tx, &name, Some(expected.as_deref().unwrap_or_default()))? {
            tx.execute("DELETE FROM attachment_cleanup WHERE path=?1", [name])?;
        }
    }
    Ok(())
}
