//! Proof of each PDF already copied from an unfinished source row.
//! A total count cannot tell which attachment succeeded. Older runs without
//! this table keep the usual requirement to provide the source PDF again.
use super::plan::CONFLICT;
use crate::{Attachment, Result, attachments::CopyReceipt};
use reference_domain::transfer::Retry;
use rusqlite::{Connection, Transaction, params};

const HELD: &str = "CREATE TABLE scrinium_import_held (
    batch INTEGER PRIMARY KEY REFERENCES import_runs(batch),
    count INTEGER NOT NULL CHECK(count>0)
) STRICT";

pub(super) fn held_installed(db: &Connection) -> Result<bool> {
    crate::schema::optional_table(db, "scrinium_import_held", HELD, CONFLICT)
}

pub(super) fn record_held(tx: &Transaction<'_>, batch: i64, count: i64) -> Result<()> {
    if !held_installed(tx)? {
        tx.execute_batch(HELD)?;
    }
    tx.execute(
        "INSERT INTO scrinium_import_held(batch,count) VALUES(?1,?2)
        ON CONFLICT(batch) DO UPDATE SET count=count+excluded.count",
        params![batch, count],
    )?;
    Ok(())
}

const SCHEMA: &str = "CREATE TABLE scrinium_import_copies (
    batch INTEGER NOT NULL,
    position INTEGER NOT NULL,
    slot INTEGER NOT NULL,
    attachment INTEGER NOT NULL,
    sha256 TEXT NOT NULL CHECK(length(sha256)=64),
    reused INTEGER NOT NULL CHECK(reused IN (0,1)),
    PRIMARY KEY(batch,position,slot),
    FOREIGN KEY(batch,position) REFERENCES import_lines(batch,position) ON DELETE CASCADE
) STRICT";

pub(super) fn installed(db: &Connection) -> Result<bool> {
    crate::schema::optional_table(db, "scrinium_import_copies", SCHEMA, CONFLICT)
}

pub(super) fn read(
    db: &Connection,
    batch: i64,
    position: usize,
    found: &mut Retry<CopyReceipt>,
) -> Result<()> {
    let mut query = db.prepare_cached(
        "SELECT slot,attachment,sha256 FROM scrinium_import_copies WHERE batch=?1 AND position=?2",
    )?;
    let mut rows = query.query(params![batch, position as i64])?;
    while let Some(row) = rows.next()? {
        let slot = row.get::<_, u32>(0)? as usize;
        found.inherit(
            position,
            slot,
            CopyReceipt {
                id: row.get(1)?,
                sha: row.get(2)?,
            },
        );
    }
    Ok(())
}

// Publish the count and the proof in the same transaction as the managed
// file. On restart an unfinished row may no longer have its source files.
pub(super) fn published(
    tx: &Transaction<'_>,
    batch: i64,
    position: i64,
    slot: usize,
    receipt: CopyReceipt,
) -> Result<()> {
    let remaining: i64 = tx.query_row(
        "UPDATE import_lines SET attached=attached+1, missing=missing-1
         WHERE batch=?1 AND position=?2 AND missing>0 RETURNING missing",
        (batch, position),
        |row| row.get(0),
    )?;
    if remaining > 0 {
        insert(tx, batch, position, slot, &receipt, false)?;
    }
    Ok(())
}

fn insert(
    tx: &Transaction<'_>,
    batch: i64,
    position: i64,
    slot: usize,
    receipt: &CopyReceipt,
    reused: bool,
) -> Result<()> {
    if !installed(tx)? {
        tx.execute_batch(SCHEMA)?;
    }
    tx.prepare_cached("INSERT INTO scrinium_import_copies VALUES(?1,?2,?3,?4,?5,?6)")?
        .execute(params![
            batch,
            position,
            slot as i64,
            receipt.id,
            receipt.sha,
            reused
        ])?;
    Ok(())
}

#[derive(Default)]
pub(super) struct Completed(Vec<(usize, CopyReceipt, bool)>);

impl Completed {
    pub(super) fn add(&mut self, slot: usize, item: Attachment, reused: bool) -> Result<()> {
        if !item.missing {
            self.0.push((
                slot,
                CopyReceipt {
                    id: item.id,
                    sha: item.sha256.ok_or(CONFLICT)?,
                },
                reused,
            ));
        }
        Ok(())
    }

    pub(super) fn count(&self) -> usize {
        self.0.len()
    }

    pub(super) fn record(
        &self,
        tx: &Transaction<'_>,
        batch: i64,
        position: i64,
        expected: usize,
    ) -> Result<()> {
        // Replace provisional receipts with the final set, including files
        // verified without copying. Completed rows only retain reuse counts.
        if expected > 1 && installed(tx)? {
            tx.execute(
                "DELETE FROM scrinium_import_copies WHERE batch=?1 AND position=?2",
                (batch, position),
            )?;
        }
        let partial = self.count() < expected;
        for (slot, receipt, reused) in &self.0 {
            if partial || *reused {
                insert(tx, batch, position, *slot, receipt, *reused)?;
            }
        }
        Ok(())
    }
}
