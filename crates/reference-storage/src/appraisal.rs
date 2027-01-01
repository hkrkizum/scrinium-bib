//! Report-level assessment rows with independently retained evidence.
use crate::{
    SqliteStore, StorageError, attachments,
    pdf_index::REVISION,
    research::{Error, Result, latest, storage, write},
    worksheet::evidence,
};
use reference_application::AppraisalStore;
use reference_domain::{
    ReferenceId,
    appraisal::{Appraisal, Entry},
    research::{ResearchAction, ResearchEvent},
    worksheet::SavedEvidence,
};
use rusqlite::{Connection, Row, params};
use std::collections::HashMap;

fn active(db: &Connection, member: &ResearchEvent) -> Result<ReferenceId> {
    if member.action == ResearchAction::Removed
        || latest(db, member.project, member.report)?.as_ref() != Some(member)
    {
        return Err(Error::Conflict);
    }
    evidence::owner(db, member.report)
}

fn read(row: &Row<'_>) -> Result<Appraisal> {
    let field = |key: &str| row.get(key).map_err(storage);
    let value = if let Some(method) = row.get::<_, Option<String>>("method").map_err(storage)? {
        Appraisal::Risk {
            method,
            version: field("version")?,
            target: field("target")?,
            domain: field("domain")?,
            judgement: field("judgement")?,
            reason: field("reason")?,
        }
    } else {
        Appraisal::Measurement {
            group: field("arm")?,
            time: field("timepoint")?,
            outcome: field("outcome")?,
            value: field("value")?,
            unit: field("unit")?,
        }
    };
    if !value.valid() {
        return Err(storage(StorageError::InvalidField("appraisal")));
    }
    Ok(value)
}

fn save_row(
    db: &Connection,
    member: &ResearchEvent,
    previous: Option<&Entry>,
    value: &Appraisal,
) -> Result<i64> {
    let columns: [Option<&str>; 11] = match value {
        Appraisal::Risk {
            method,
            version,
            target,
            domain,
            judgement,
            reason,
        } => [
            Some(method),
            Some(version),
            Some(target),
            Some(domain),
            Some(judgement),
            Some(reason),
            None,
            None,
            None,
            None,
            None,
        ],
        Appraisal::Measurement {
            group,
            time,
            outcome,
            value,
            unit,
        } => [
            None,
            None,
            None,
            None,
            None,
            None,
            Some(group),
            Some(time),
            Some(outcome),
            Some(value),
            Some(unit),
        ],
    };
    let key = (member.project.0, member.report.0);
    let mut stmt = db.prepare_cached(if previous.is_some() {
        "UPDATE research_appraisals
         SET (method,version,target,domain,judgement,reason,arm,timepoint,outcome,value,unit)
            =(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11),entry_revision=entry_revision+1
         WHERE project_id=?12 AND token=?13 AND id=?14 AND entry_revision=?15 RETURNING id"
    } else {
        "INSERT INTO research_appraisals
         (method,version,target,domain,judgement,reason,arm,timepoint,outcome,value,unit,project_id,token)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13) RETURNING id"
    }).map_err(storage)?;
    for (i, value) in columns.iter().enumerate() {
        stmt.raw_bind_parameter(i + 1, value).map_err(storage)?;
    }
    stmt.raw_bind_parameter(12, key.0).map_err(storage)?;
    stmt.raw_bind_parameter(13, key.1).map_err(storage)?;
    if let Some(old) = previous {
        stmt.raw_bind_parameter(14, old.id).map_err(storage)?;
        stmt.raw_bind_parameter(15, old.revision).map_err(storage)?;
    }
    let mut rows = stmt.raw_query();
    rows.next()
        .map_err(storage)?
        .ok_or(Error::Conflict)?
        .get(0)
        .map_err(storage)
}

// Locate the exact confirmed link in this project. Matching only the shared
// attachment ID would allow a different report or project to supply a quote.
fn confirmed(db: &Connection, member: &ResearchEvent, source: &SavedEvidence) -> Result<i64> {
    let mut stmt = db.prepare_cached(
        "SELECT * FROM research_evidence WHERE project_id=? AND token=? AND field_id=? AND attachment_id=?"
    ).map_err(storage)?;
    let mut rows = stmt
        .query((
            member.project.0,
            member.report.0,
            source.field.0,
            source.source.attachment_id,
        ))
        .map_err(storage)?;
    while let Some(row) = rows.next().map_err(storage)? {
        let (saved, version) = evidence::read(row)?;
        if version == REVISION && &saved == source {
            return row.get("id").map_err(storage);
        }
    }
    Err(Error::Conflict)
}

impl AppraisalStore for SqliteStore {
    type Error = StorageError;

    fn appraisals(&self, member: &ResearchEvent) -> Result<Vec<Entry>> {
        let db = self.db.unchecked_transaction().map_err(storage)?;
        let work = active(&db, member)?;
        let mut stmt = db
            .prepare_cached(
                "SELECT a.*,s.* FROM research_appraisals a LEFT JOIN research_appraisal_sources s
             ON s.entry=a.id WHERE a.project_id=? AND a.token=? ORDER BY a.id",
            )
            .map_err(storage)?;
        let mut files = HashMap::new();
        let mut rows = stmt
            .query((member.project.0, member.report.0))
            .map_err(storage)?;
        let mut entries = vec![];
        while let Some(row) = rows.next().map_err(storage)? {
            let source = row
                .get::<_, Option<i64>>("entry")
                .map_err(storage)?
                .map(|_| evidence::checked_row(&db, row, work, &mut files))
                .transpose()?;
            entries.push(Entry {
                id: row.get("id").map_err(storage)?,
                revision: row.get("entry_revision").map_err(storage)?,
                value: read(row)?,
                source,
            });
        }
        Ok(entries)
    }

    fn save_appraisal(
        &mut self,
        member: &ResearchEvent,
        previous: Option<&Entry>,
        value: &Appraisal,
        source: Option<&SavedEvidence>,
    ) -> Result<()> {
        if !value.valid() {
            return Err(Error::InvalidValue);
        }
        let changed = previous.and_then(|old| old.source.as_ref()) != source;
        let verified = source
            .filter(|_| changed)
            .map(|link| evidence::verify_source(self, member, &link.source))
            .transpose()?;
        write(self, |db| {
            let work = active(db, member)?;
            let id = save_row(db, member, previous, value)?;
            if !changed {
                return Ok(());
            }
            db.execute("DELETE FROM research_appraisal_sources WHERE entry=?", [id])
                .map_err(storage)?;
            if let (Some(link), Some((file, stamp))) = (source, verified) {
                evidence::require_stamp(&file.path, &stamp)?;
                if file.work_id != work
                    || attachments::load(db, file.id).map_err(storage)? != file
                    || !evidence::matches_page(db, &link.source)?
                {
                    return Err(Error::Conflict);
                }
                let original = confirmed(db, member, link)?;
                db.execute(
                    "INSERT INTO research_appraisal_sources
                     (entry,field_id,attachment_id,name,digest,revision,page,printed,start,stop,quote,bounds)
                     SELECT ?1,field_id,attachment_id,name,digest,revision,page,printed,start,stop,quote,bounds
                     FROM research_evidence WHERE id=?2",
                    (id,original),
                ).map_err(storage)?;
                evidence::require_stamp(&file.path, &stamp)?;
            }
            Ok(())
        })
    }

    fn delete_appraisal(&mut self, member: &ResearchEvent, previous: &Entry) -> Result<()> {
        write(self, |db| {
            active(db, member)?;
            let changes = db.execute(
                "DELETE FROM research_appraisals WHERE id=? AND entry_revision=? AND project_id=? AND token=?",
                params![previous.id,previous.revision,member.project.0,member.report.0],
            ).map_err(storage)?;
            if changes != 1 {
                return Err(Error::Conflict);
            }
            Ok(())
        })
    }
}
