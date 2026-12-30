//! Proof of each PDF already copied from an unfinished source row.
//! A total count cannot tell which attachment succeeded. Older runs without
//! this table keep the usual requirement to provide the source PDF again.
use super::{CONFLICT, Preview, Result, resume};
use crate::{Attachment, AttachmentMode};
use rusqlite::{Connection, Transaction, params};
use std::collections::HashMap;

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
    resume::has_schema(db, "scrinium_import_copies", SCHEMA)
}

#[derive(Debug, PartialEq, Eq, Clone)]
pub(super) struct Receipt {
    id: i64,
    sha: String,
}

impl Receipt {
    pub(super) fn matches(&self, old: &Attachment) -> bool {
        old.mode == AttachmentMode::Managed
            && old.id == self.id
            && old.sha256.as_deref() == Some(self.sha.as_str())
    }
}

pub(super) type Receipts = HashMap<(usize, usize), Receipt>;

pub(super) fn read(
    db: &Connection,
    batch: i64,
    position: usize,
    found: &mut Receipts,
) -> Result<()> {
    let mut query = db.prepare_cached(
        "SELECT slot,attachment,sha256 FROM scrinium_import_copies WHERE batch=?1 AND position=?2",
    )?;
    let mut rows = query.query(params![batch, position as i64])?;
    while let Some(row) = rows.next()? {
        let slot = row.get::<_, u32>(0)? as usize;
        found.insert(
            (position, slot),
            Receipt {
                id: row.get(1)?,
                sha: row.get(2)?,
            },
        );
    }
    Ok(())
}

impl Preview {
    /// Whether this retry can verify the original managed copy without its source.
    pub fn recheck_copy(&self, row: usize, slot: usize) -> bool {
        self.root.is_some()
            && self
                .rows
                .get(row)
                .and_then(|item| item.pdfs.get(slot))
                .is_some_and(Option::is_none)
            && self.prior_copy(row, slot).is_some()
    }
}

#[derive(Default)]
pub(super) struct Completed(Vec<(usize, Receipt, bool)>);

impl Completed {
    pub(super) fn add(&mut self, slot: usize, item: Attachment, reused: bool) -> Result<()> {
        if !item.missing {
            self.0.push((
                slot,
                Receipt {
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
        // Normal complete imports need neither a new table nor duplicate hashes.
        let partial = self.count() < expected;
        if self.0.is_empty() || (!partial && !self.0.iter().any(|entry| entry.2)) {
            return Ok(());
        }
        if !installed(tx)? {
            tx.execute_batch(SCHEMA)?;
        }
        let mut insert =
            tx.prepare_cached("INSERT INTO scrinium_import_copies VALUES(?1,?2,?3,?4,?5,?6)")?;
        for (slot, receipt, reused) in &self.0 {
            if partial || *reused {
                insert.execute(params![
                    batch,
                    position,
                    *slot as i64,
                    receipt.id,
                    receipt.sha,
                    reused
                ])?;
            }
        }
        Ok(())
    }
}
