//! The immutable trash receipt distinguishes a merge from a subsequent
//! manual restore and deletion. History grants no authority over files.
use super::{Result, STALE, SqliteStore};
use reference_domain::Reference;
use rusqlite::{Connection, OptionalExtension, Transaction, params};

const SCHEMA: &str = "CREATE TABLE scrinium_merges (
    receipt INTEGER PRIMARY KEY,
    donor INTEGER NOT NULL,
    donor_key TEXT NOT NULL,
    survivor INTEGER NOT NULL,
    survivor_key TEXT NOT NULL,
    attached INTEGER NOT NULL,
    created TEXT NOT NULL DEFAULT CURRENT_TIMESTAMP,
    undone INTEGER NOT NULL DEFAULT 0 CHECK(undone IN (0,1))
) STRICT";

fn installed(db: &Connection) -> Result<bool> {
    let sql: Option<String> = db
        .prepare_cached(
            "SELECT sql FROM sqlite_schema WHERE name='scrinium_merges' COLLATE NOCASE",
        )?
        .query_row([], |row| row.get(0))
        .optional()?;
    match sql.as_deref() {
        None => Ok(false),
        Some(SCHEMA) => Ok(true),
        Some(_) => Err(STALE),
    }
}

pub(super) fn record(
    tx: &Transaction<'_>,
    donor: &Reference,
    survivor: &Reference,
    files: usize,
) -> Result<()> {
    if !installed(tx)? {
        tx.execute_batch(SCHEMA)?;
    }
    let changed = tx.execute(
        "INSERT INTO scrinium_merges(receipt,donor,donor_key,survivor,survivor_key,attached)
         SELECT id,work_id,?2,?3,?4,?5 FROM trash WHERE work_id=?1",
        params![
            donor.id.0,
            donor.citation_key.as_str(),
            survivor.id.0,
            survivor.citation_key.as_str(),
            i64::try_from(files).map_err(|_| STALE)?
        ],
    )?;
    if changed != 1 {
        return Err(STALE);
    }
    Ok(())
}

pub(super) fn undo(
    tx: &Transaction<'_>,
    receipt: Option<i64>,
    donor: i64,
    survivor: i64,
) -> Result<()> {
    if !installed(tx)? || tx.execute(
        "UPDATE scrinium_merges SET undone=1 WHERE receipt=?1 AND donor=?2 AND survivor=?3 AND undone=0",
        params![receipt, donor, survivor],
    )? != 1 {
        return Err(STALE);
    }
    Ok(())
}

// A link can only be used as a suggestion for a source already attributed
// to this donor. Do not infer a survivor from a DOI or from a retired key.
pub(crate) fn target(db: &Connection, donor: i64) -> Result<Option<(i64, i64)>> {
    if !installed(db)? {
        return Ok(None);
    }
    Ok(db
        .prepare_cached(
            "SELECT m.survivor,m.receipt FROM trash t
         JOIN scrinium_merges m ON m.receipt=t.id AND m.donor=t.work_id
         JOIN works d ON d.id=m.donor AND d.citation_key=m.donor_key
         JOIN works w ON w.id=m.survivor AND w.citation_key=m.survivor_key
         WHERE t.work_id=?1 AND m.undone=0 AND NOT EXISTS(SELECT 1 FROM trash WHERE work_id=w.id)",
        )?
        .query_row([donor], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?)
}

/// One past consolidation. Stored keys remain available after permanent deletion.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Merge {
    /// Identity of the trash event at the time of consolidation.
    pub receipt: i64,
    /// Original citation key.
    pub donor_key: String,
    /// Citation key chosen by the user.
    pub survivor_key: String,
    /// Attachments transferred at that time.
    pub attached: usize,
    /// Timestamp in UTC.
    pub created: String,
    /// Whether this exact consolidation was explicitly reversed.
    pub undone: bool,
    /// The donor is still in the same trash entry and the survivor is active.
    pub active: bool,
}

impl SqliteStore {
    /// The most recent 100 merge decisions, including reverted or retired links.
    pub fn duplicate_history(&self) -> Result<Vec<Merge>> {
        let tx = self.db.unchecked_transaction()?;
        if !installed(&tx)? {
            return Ok(Vec::new());
        }
        let mut stmt = tx.prepare(
            "SELECT receipt,donor_key,survivor_key,attached,created,undone,donor
             FROM scrinium_merges ORDER BY receipt DESC LIMIT 100",
        )?;
        let mut rows = stmt.query([])?;
        let mut result = Vec::new();
        while let Some(row) = rows.next()? {
            let receipt = row.get(0)?;
            result.push(Merge {
                receipt,
                donor_key: row.get(1)?,
                survivor_key: row.get(2)?,
                attached: row.get::<_, u32>(3)? as usize,
                created: row.get(4)?,
                undone: row.get(5)?,
                active: target(&tx, row.get(6)?)?.is_some_and(|(_, id)| id == receipt),
            });
        }
        Ok(result)
    }
}
