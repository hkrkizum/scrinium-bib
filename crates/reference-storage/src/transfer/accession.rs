//! Review retained EndNote accessions without inferring IDs from unrelated formats.
use super::{plan::CONFLICT, target::Target};
use crate::{
    Result, SqliteStore,
    migration::{check_preview, check_schema},
    records::{read_records, replace_in},
};
use reference_application::EditOutcome;
use reference_domain::{Reference, ReferenceId, public_link::numeric_pmid};
use rusqlite::{Connection, OpenFlags};
use std::path::Path;

/// One library-bound proposal. Applying it never replaces a populated PMID.
#[derive(Clone, Debug)]
pub struct Accession {
    target: Target,
    original: Reference,
    raw: String,
    pmid: String,
    duplicate: bool,
}

impl Accession {
    /// Current record shown to the user.
    pub fn reference(&self) -> &Reference {
        &self.original
    }

    /// Unmodified accession stored as metadata.
    pub fn raw(&self) -> &str {
        &self.raw
    }

    /// Suggested numeric PubMed ID, including its leading zeros.
    pub fn pmid(&self) -> &str {
        &self.pmid
    }

    /// Whether a different active work already uses the same PMID.
    pub fn duplicate(&self) -> bool {
        self.duplicate
    }

    /// Fill only the blank PMID after rechecking identity and the entire reviewed record.
    pub fn approve(&self, path: &Path) -> Result<()> {
        self.target.check_file(path)?;
        let writer = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        let mut store = SqliteStore::connect_checked(writer, false, |tx| self.target.check(tx))?;
        let tx = crate::writers::foreground(&mut store.db)?;
        self.target.check(&tx)?;
        check_schema(&tx, false)?;
        let id = self.original.id;
        if !from_endnote(&tx, id)? || duplicate(&tx, &self.pmid, id)? != self.duplicate {
            return Err(CONFLICT);
        }
        let mut corrected = self.original.bibliography.clone();
        corrected.pmid = Some(self.pmid.clone());
        if !matches!(
            replace_in(&tx, &self.original, &corrected)?,
            EditOutcome::Updated
        ) {
            return Err(CONFLICT);
        }
        tx.commit()?;
        Ok(())
    }
}

fn from_endnote(db: &Connection, id: ReferenceId) -> Result<bool> {
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM import_runs WHERE format='endnote' AND batch=(
        SELECT max(batch) FROM import_lines WHERE work_id=?1
    )",
        )?
        .exists([id.0])?)
}

fn duplicate(db: &Connection, pmid: &str, id: ReferenceId) -> Result<bool> {
    Ok(db
        .prepare_cached(
            "SELECT 1 FROM search_index i WHERE pmid=?1 AND id<>?2
        AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id=i.id)",
        )?
        .exists((pmid, id.0))?)
}

/// Find the next active record with a blank PMID and one unambiguous numeric EndNote accession.
/// Start with no cursor, then pass the previous record ID to move on without writing.
pub fn next_accession(path: &Path, after: Option<ReferenceId>) -> Result<Option<Accession>> {
    let (target, mut db) = Target::read(path)?;
    let tx = db.transaction()?;
    target.check(&tx)?;
    check_preview(&tx)?;
    let mut query = tx.prepare(
        "SELECT DISTINCT m.work_id FROM work_metadata m
        LEFT JOIN work_details d ON d.work_id=m.work_id
        WHERE m.name='accession-number' AND m.author IS NULL AND m.work_id>?1
        AND (d.pmid IS NULL OR trim(d.pmid)='')
        AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id=m.work_id)
        ORDER BY m.work_id",
    )?;
    for id in query.query_map([after.map_or(0, |id| id.0)], |r| r.get::<_, i64>(0))? {
        let id = ReferenceId(id?);
        if !from_endnote(&tx, id)? {
            continue;
        }
        let Some(original) = read_records(&tx, "WHERE w.id=?1", "w.id", [id.0])?.pop() else {
            continue;
        };
        let fields = &original.bibliography.metadata;
        if fields.iter().any(|f| f.name == "pmid") {
            continue;
        }
        let mut ids = fields
            .iter()
            .filter(|f| f.author.is_none() && f.name == "accession-number")
            .filter_map(|f| numeric_pmid(&f.value).map(|id| (f.value.clone(), id)));
        let Some((raw, pmid)) = ids.next() else {
            continue;
        };
        if ids.any(|(_, id)| id != pmid) {
            continue;
        }
        let duplicate = duplicate(&tx, &pmid, id)?;
        return Ok(Some(Accession {
            target,
            original,
            raw,
            pmid,
            duplicate,
        }));
    }
    Ok(None)
}
