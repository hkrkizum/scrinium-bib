//! SQLite facts consulted by the application matcher, on one consistent snapshot.
use super::plan::{CONFLICT, PreviewRow, digest, format_name};
use crate::{Result, StorageError, records::read_records};
use reference_application::transfer::{
    Format, ImportedRecord,
    matching::{Candidate, Catalog, Seen, candidate},
};
use reference_domain::{
    Reference, ReferenceId,
    identity::Identity,
    transfer::{History, Source},
};
use rusqlite::{Connection, params};

// NUL cannot occur in parsed input. Keep the historical digest for records
// that do not refer to BibTeX declarations, including all other formats.
fn fingerprint(record: &ImportedRecord) -> String {
    if record.string_bindings.is_empty() {
        return digest(record.raw.as_bytes());
    }
    let mut content = record.raw.clone();
    for (key, value) in &record.string_bindings {
        content.push('\0');
        content.push_str(key);
        content.push('\0');
        content.push_str(value);
    }
    digest(content.as_bytes())
}

struct Snapshot<'a> {
    db: &'a Connection,
    origin: &'a str,
    fingerprint: &'a str,
    exclude: Option<i64>,
}

impl Catalog for Snapshot<'_> {
    type Error = StorageError;

    fn source(&self) -> Result<Source> {
        let mut statement = self.db.prepare_cached(
            "SELECT work_id,fingerprint=?2 FROM import_lines
             WHERE origin=?1 AND decision IN ('add','update','keep') AND batch IS NOT ?3
             ORDER BY batch DESC,position DESC",
        )?;
        let mut history = History::default();
        let mut rows = statement.query(params![self.origin, self.fingerprint, self.exclude])?;
        while let Some(row) = rows.next()? {
            history.observe(row.get::<_, Option<i64>>(0)?.map(ReferenceId), row.get(1)?);
        }
        Ok(history.resolve())
    }

    fn identifiers(&self, identity: &Identity) -> Result<Vec<ReferenceId>> {
        Ok(self
            .db
            .prepare_cached(
                "SELECT id FROM (
                SELECT id FROM search_index WHERE doi=?1 AND doi<>''
                UNION SELECT id FROM search_index WHERE pmid=?2 AND pmid<>''
             ) AS hit WHERE ?3 IS NULL OR NOT EXISTS (
                SELECT 1 FROM import_lines WHERE batch=?3 AND work_id=hit.id AND decision='add'
             ) LIMIT 3",
            )?
            .query_map(params![identity.doi, identity.pmid, self.exclude], |r| {
                r.get(0).map(ReferenceId)
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn titles(&self, title: &str, year: Option<i32>) -> Result<Vec<ReferenceId>> {
        Ok(self.db.prepare_cached(
            "SELECT w.id FROM works w WHERE w.id IN (SELECT id FROM search_index WHERE title=?1)
             AND (w.year IS ?2 OR w.year IS NULL OR ?2 IS NULL)
             AND (?3 IS NULL OR NOT EXISTS (
               SELECT 1 FROM import_lines WHERE batch=?3 AND work_id=w.id AND decision='add'
             )) LIMIT 2",
        )?.query_map(params![title,year,self.exclude],|r|r.get(0).map(ReferenceId))?
            .collect::<rusqlite::Result<_>>()?)
    }

    fn load(&self, id: ReferenceId) -> Result<Option<Reference>> {
        Ok(read_records(self.db, "WHERE w.id=?1", "w.id", [id.0])?.pop())
    }

    fn trashed(&self, id: ReferenceId) -> Result<bool> {
        Ok(self
            .db
            .prepare_cached("SELECT 1 FROM trash WHERE work_id=?1")?
            .exists([id.0])?)
    }

    fn survivor(&self, id: ReferenceId) -> Result<Option<(ReferenceId, i64)>> {
        Ok(crate::duplicates::history::target(self.db, id.0)?
            .map(|(target, receipt)| (ReferenceId(target), receipt)))
    }

    fn competing(
        &self,
        identity: &Identity,
        donor: ReferenceId,
        survivor: ReferenceId,
    ) -> Result<bool> {
        Ok(self
            .db
            .prepare_cached(
                "SELECT 1 FROM search_index
             WHERE ((doi=?1 AND doi<>'') OR (pmid=?2 AND pmid<>''))
             AND id NOT IN (?3,?4)",
            )?
            .exists(params![identity.doi, identity.pmid, donor.0, survivor.0])?)
    }

    fn reserved(&self, key: &str) -> Result<bool> {
        Ok(self
            .db
            .prepare_cached(
                "SELECT 1 FROM works WHERE citation_key=?1
            UNION ALL SELECT 1 FROM retired_keys WHERE citation_key=?1",
            )?
            .exists([key])?)
    }
}

// Compare only associations for the proposed match. The original PDF bytes
// are checked separately when importing, without scanning unrelated files.
fn associations(db: &Connection, existing: &Option<Reference>) -> Result<Option<String>> {
    let Some(work) = existing else {
        return Ok(None);
    };
    let state = db
        .prepare_cached(
            "SELECT json_group_array(json_array(id,role,mode,name,path,sha256,origin) ORDER BY id)
         FROM attachments WHERE work_id=?1",
        )?
        .query_row([work.id.0], |r| r.get::<_, String>(0))?;
    Ok(Some(digest(state.as_bytes())))
}

// An explicit Separate may refer to a duplicate within this very file.
// Only for that decision, ignore additions made by this batch itself.
pub(super) fn recheck(
    db: &Connection,
    row: &PreviewRow,
    exclude_additions: Option<i64>,
) -> Result<()> {
    let Candidate {
        status,
        existing,
        verified,
        merged,
    } = candidate(
        &Snapshot {
            db,
            origin: &row.origin,
            fingerprint: &row.fingerprint,
            exclude: exclude_additions,
        },
        &row.record.work,
    )?;
    if row.verified && !verified
        || status != row.matched
        || merged != row.merged
        || existing != row.existing
        || associations(db, &existing)? != row.associations
    {
        return Err(CONFLICT);
    }
    Ok(())
}

pub(super) fn compare(
    seen: &mut Seen,
    db: &Connection,
    record: ImportedRecord,
    format: Format,
    source: &str,
    pdfs: Vec<Option<String>>,
    template: &str,
) -> Result<PreviewRow> {
    let fingerprint = fingerprint(&record);
    let identity = record.origin(&fingerprint);
    let origin = digest(format!("{}\0{source}\0{identity}", format_name(format)).as_bytes());
    let snapshot = Snapshot {
        db,
        origin: &origin,
        fingerprint: &fingerprint,
        exclude: None,
    };
    let proposal = seen
        .compare(&snapshot, &record, &fingerprint, template)?
        .ok_or(StorageError::InvalidField("citation template"))?;
    Ok(PreviewRow {
        key: proposal.key,
        associations: associations(db, &proposal.matched.existing)?,
        existing: proposal.matched.existing,
        status: proposal.status,
        matched: proposal.matched.status,
        merged: proposal.matched.merged,
        conflict: proposal.conflict,
        verified: proposal.verified,
        record,
        missing: pdfs.iter().filter(|pdf| pdf.is_none()).count(),
        pdfs,
        origin,
        fingerprint,
    })
}
