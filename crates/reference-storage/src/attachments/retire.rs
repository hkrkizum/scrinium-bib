//! Deletion receipts carry the approved digest through a crash or sharing
//! violation. A legacy path by itself never authorizes unlinking a file.
use super::{
    paths::{local_entry, managed_dir, managed_path},
    staging::digest,
};
use crate::{Result, StorageError, StorageError::Attachment as Invalid};
use rusqlite::{Connection, OptionalExtension, Transaction, params};
use std::{fs, io};

const SCHEMA: &str = "CREATE TABLE scrinium_cleanup_digest (
    path TEXT PRIMARY KEY REFERENCES attachment_cleanup(path) ON DELETE CASCADE,
    sha256 TEXT NOT NULL CHECK(length(sha256)=64)
) STRICT";

fn installed(tx: &Transaction<'_>) -> Result<bool> {
    crate::schema::optional_table(tx, "scrinium_cleanup_digest", SCHEMA, Invalid)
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

pub(super) fn retry(db: &mut Connection) -> Result<bool> {
    let names = db
        .prepare("SELECT path FROM attachment_cleanup")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for name in names {
        let tx = crate::writers::foreground(db)?;
        crate::migration::check_schema(&tx, false)?;
        let sql = if installed(&tx)? {
            "SELECT d.sha256 FROM attachment_cleanup c LEFT JOIN scrinium_cleanup_digest d USING(path) WHERE c.path=?1"
        } else {
            "SELECT NULL FROM attachment_cleanup WHERE path=?1"
        };
        // Re-read the receipt after acquiring the lock. Another opener may
        // already have recovered or replaced it. One bad path cannot block
        // unrelated jobs, and a failed job remains queued.
        if let Some(expected) = tx
            .query_row(sql, [&name], |row| row.get::<_, Option<String>>(0))
            .optional()?
            && matches!(
                remove_unused(&tx, &name, Some(expected.as_deref().unwrap_or_default())),
                Ok(true)
            )
        {
            tx.execute("DELETE FROM attachment_cleanup WHERE path=?1", [&name])?;
        }
        tx.commit()?;
    }
    Ok(!db.prepare("SELECT 1 FROM attachment_cleanup")?.exists([])?)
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

fn retryable(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        io::ErrorKind::PermissionDenied
            | io::ErrorKind::ReadOnlyFilesystem
            | io::ErrorKind::ResourceBusy
            | io::ErrorKind::WouldBlock
    ) || cfg!(windows) && matches!(error.raw_os_error(), Some(32 | 33))
}

// Only the unlink of a validated, unreferenced regular file can be deferred.
// Reject malformed paths, links and unexpected directories even on retry.
pub(super) fn remove_unused(
    tx: &Transaction<'_>,
    filename: &str,
    receipt: Option<&str>,
) -> Result<bool> {
    let file = managed_path(&managed_dir(tx)?, filename)?;
    if tx
        .prepare("SELECT 1 FROM attachments WHERE path=?1 AND mode='managed'")?
        .exists([filename])?
    {
        return Ok(true);
    }
    let Some(meta) = local_entry(&file)? else {
        return Ok(true);
    };
    if !meta.is_file() {
        return Err(Invalid);
    }
    if let Some(expected) = receipt
        && !digest(&file).is_ok_and(|actual| actual == expected)
    {
        return Ok(false);
    }
    match fs::remove_file(file) {
        Ok(()) => Ok(true),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) if retryable(&e) => Ok(false),
        Err(e) => Err(e.into()),
    }
}
