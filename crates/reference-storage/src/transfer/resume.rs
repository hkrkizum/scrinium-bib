//! Continue a reviewed input without assigning identities from a different
//! file. Each retry is an independent receipt; row numbers always refer to
//! the original input, including when a retry itself is interrupted.
use super::{
    copies,
    plan::{Action, CONFLICT, Continuation, Input, Preview, Receipts, Status, format_name},
    target::read_only,
};
use crate::{Result, attachments::CopyReceipt};
use rusqlite::{Connection, Transaction, params};

const SCHEMA: &str = "CREATE TABLE scrinium_import_progress (
    batch INTEGER PRIMARY KEY REFERENCES import_runs(batch),
    parent INTEGER UNIQUE REFERENCES import_runs(batch) CHECK(parent < batch),
    stopped INTEGER NOT NULL DEFAULT 1 CHECK(stopped IN (0,1)),
    mismatched INTEGER NOT NULL DEFAULT 0 CHECK(mismatched >= 0)
) STRICT";

pub(super) fn installed(db: &Connection) -> Result<bool> {
    crate::schema::optional_table(db, "scrinium_import_progress", SCHEMA, CONFLICT)
}

impl Preview {
    /// Build a new read-only preview of uncommitted rows and missing PDFs.
    /// Explicit skips, invalid rows and completed work are not reconsidered.
    pub fn resume(mut self, batch: i64) -> Result<Self> {
        if self.retry.is_some() || !matches!(self.input, Input::File(_)) {
            return Err(CONFLICT);
        }
        let mut reader = read_only(&self.target.path)?;
        let tx = reader.transaction()?;
        self.target.check(&tx)?;
        require_latest(&tx, &self, batch)?;
        let lineage = if installed(&tx)? {
            "SELECT ?1 UNION SELECT p.parent FROM scrinium_import_progress p
             JOIN lineage x ON x.batch=p.batch WHERE p.parent IS NOT NULL"
        } else {
            "SELECT ?1"
        };
        let has_copies = copies::installed(&tx)?;
        let mut copies = Receipts::new();
        let mut statement = tx.prepare(&format!(
            "WITH RECURSIVE lineage(batch) AS ({lineage})
             SELECT position,missing,work_id,origin,fingerprint,batch FROM import_lines
             WHERE batch IN (SELECT batch FROM lineage) ORDER BY batch DESC"
        ))?;
        // The most recent decision for each position supersedes its parent.
        // For a pending row, a retry without a source folder or interrupted
        // before copying must not hide earlier proof for any individual PDF.
        let mut seen = vec![None; self.rows.len()];
        let mut records = statement.query([batch])?;
        while let Some(record) = records.next()? {
            let pos = record.get::<_, u32>(0)? as usize;
            let slot = seen.get_mut(pos).ok_or(CONFLICT)?;
            if *slot == Some(false) || (slot.is_some() && !has_copies) {
                continue;
            }
            let original = self.rows.get(pos).ok_or(CONFLICT)?;
            if record.get::<_, String>(3)? != original.origin
                || record.get::<_, String>(4)? != original.fingerprint
            {
                return Err(CONFLICT);
            }
            let missing = record.get::<_, u32>(1)? > 0;
            if !missing && slot.is_some() {
                // A completed decision cannot have a child retry for this row.
                return Err(CONFLICT);
            }
            if missing {
                let id = record.get::<_, Option<i64>>(2)?.ok_or(CONFLICT)?;
                if original.status != Status::Existing
                    || original.existing.as_ref().is_none_or(|r| r.id.0 != id)
                {
                    return Err(CONFLICT);
                }
                if has_copies {
                    copies::read(&tx, record.get(5)?, pos, &mut copies)?;
                }
            }
            *slot = Some(missing);
        }
        let mut rows = Vec::new();
        self.rows = self
            .rows
            .into_iter()
            .enumerate()
            .filter_map(|(pos, row)| match seen.get(pos) {
                Some(Some(false)) | None => None,
                state => {
                    rows.push((pos, state == Some(&Some(true))));
                    Some(row)
                }
            })
            .collect();
        if rows.is_empty() {
            return Err(CONFLICT);
        }
        self.approvals.clear();
        self.retry = Some(Continuation {
            parent: batch,
            rows,
            copies,
        });
        Ok(self)
    }

    /// Original batch selected for a continuation, if any.
    pub fn resumed_from(&self) -> Option<i64> {
        self.retry.as_ref().map(|r| r.parent)
    }

    /// The bibliographic decision is already committed. Only files may be retried.
    pub fn pdf_retry(&self, index: usize) -> bool {
        self.retry
            .as_ref()
            .and_then(|r| r.rows.get(index))
            .is_some_and(|&(_, pdf)| pdf)
    }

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

    pub(super) fn prior_copy(&self, row: usize, slot: usize) -> Option<&CopyReceipt> {
        let retry = self.retry.as_ref()?;
        let (position, _) = retry.rows.get(row)?;
        retry.copies.get(&(*position, slot))
    }

    pub(super) fn position(&self, index: usize, action: Action) -> Result<usize> {
        if self.pdf_retry(index) && !matches!(action, Action::Keep | Action::Skip) {
            return Err(CONFLICT);
        }
        match &self.retry {
            Some(retry) => retry.rows.get(index).map(|&(pos, _)| pos).ok_or(CONFLICT),
            None => Ok(index),
        }
    }
}

fn require_latest(db: &Connection, plan: &Preview, batch: i64) -> Result<()> {
    let latest: Option<i64> = db.query_row(
        "SELECT max(batch) FROM import_runs WHERE source=?1 AND format=?2 AND digest=?3",
        params![plan.source, format_name(plan.format), plan.digest],
        |r| r.get(0),
    )?;
    if latest != Some(batch) {
        return Err(CONFLICT);
    }
    Ok(())
}

pub(super) fn start(tx: &Transaction<'_>, plan: &Preview) -> Result<i64> {
    if let Some(parent) = plan.resumed_from() {
        require_latest(tx, plan, parent)?;
    }
    copies::installed(tx)?;
    copies::held_installed(tx)?;
    if !installed(tx)? {
        tx.execute_batch(SCHEMA)?;
    }
    let batch = tx.query_row(
        "INSERT INTO import_runs (source,format,digest,total) VALUES(?1,?2,?3,?4) RETURNING batch",
        params![
            plan.source,
            format_name(plan.format),
            plan.digest,
            plan.rows.len() as i64
        ],
        |r| r.get::<_, i64>(0),
    )?;
    tx.execute(
        "INSERT INTO scrinium_import_progress(batch,parent) VALUES(?1,?2)",
        params![batch, plan.resumed_from()],
    )?;
    Ok(batch)
}
