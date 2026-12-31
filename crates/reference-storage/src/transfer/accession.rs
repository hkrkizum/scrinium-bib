//! Review retained EndNote accessions without inferring IDs from unrelated formats.
use super::{
    plan::{CONFLICT, digest},
    target::Target,
};
use crate::{
    Result, SqliteStore,
    migration::{check_preview, check_schema},
    records::{read_records, replace_in},
};
use reference_application::EditOutcome;
use reference_domain::{Reference, ReferenceId, public_link::numeric_pmid};
use reference_import::{Format, parse};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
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
        if !from_endnote(&tx, id, &self.raw, &self.pmid)?
            || duplicate(&tx, &self.pmid, id)? != self.duplicate
        {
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

// Only an insertion proves that the entire source was applied. Later
// reconciliations may copy just an abstract; even the latest source with
// an accession does not prove that the user actually selected its field.
fn from_endnote(db: &Connection, id: ReferenceId, raw: &str, pmid: &str) -> Result<bool> {
    let source = db
        .prepare_cached(
            "SELECT l.original,l.fingerprint FROM import_lines l
             JOIN import_runs r ON r.batch=l.batch
             WHERE l.work_id=?1 AND l.decision='add' AND r.format='endnote'
             AND l.original IS NOT NULL",
        )?
        .query_row([id.0], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .optional()?;
    let Some((xml, fingerprint)) = source else {
        return Ok(false);
    };
    if digest(xml.as_bytes()) != fingerprint {
        return Ok(false);
    }
    let Ok(rows) = parse(Format::EndNoteXml, xml.as_bytes()) else {
        return Ok(false);
    };
    let [row] = rows.as_slice() else {
        return Ok(false);
    };
    let work = &row.work;
    Ok(
        work.pmid.as_deref().and_then(numeric_pmid).as_deref() == Some(pmid)
            && !work.metadata.iter().any(|f| f.name == "pmid")
            && work
                .metadata
                .iter()
                .any(|f| f.author.is_none() && f.name == "accession-number" && f.value == raw),
    )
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
        JOIN import_lines l ON l.work_id=m.work_id AND l.decision='add'
        JOIN import_runs r ON r.batch=l.batch AND r.format='endnote'
        LEFT JOIN work_details d ON d.work_id=m.work_id
        WHERE m.name='accession-number' AND m.author IS NULL AND m.work_id>?1
        AND (d.pmid IS NULL OR trim(d.pmid)='')
        AND NOT EXISTS (SELECT 1 FROM trash WHERE work_id=m.work_id)
        ORDER BY m.work_id",
    )?;
    for id in query.query_map([after.map_or(0, |id| id.0)], |r| r.get::<_, i64>(0))? {
        let id = ReferenceId(id?);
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
        if ids.any(|(_, id)| id != pmid) || !from_endnote(&tx, id, &raw, &pmid)? {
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
