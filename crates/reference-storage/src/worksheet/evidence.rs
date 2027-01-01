//! Validate the original attachment and the immutable report together. All
//! expensive file reads for a new observation happen outside the writer lock.
use crate::{
    Attachment, SqliteStore, StorageError, attachments,
    pdf_index::{REVISION, fingerprint},
    research::{Error, Result, latest, require_active, storage, write},
};
use reference_domain::{
    ReferenceId,
    research::{ReportId, ResearchAction, ResearchEvent},
    worksheet::{Cell, Evidence, Field, FieldId, Observation, SavedEvidence},
};
use rusqlite::{Connection, OptionalExtension, Row, params};
use std::collections::HashMap;

pub(crate) fn owner(db: &Connection, report: ReportId) -> Result<ReferenceId> {
    require_active(db, report)?;
    db.query_row(
        "SELECT work_id FROM citation_ids WHERE token=?1",
        [report.0],
        |r| r.get(0).map(ReferenceId),
    )
    .map_err(storage)
}

// A viewer selection may precede the background index. When the projection
// exists, an exact physical page and raw quote must match it.
pub(crate) fn matches_page(db: &Connection, source: &Evidence) -> Result<bool> {
    let mut sql = db
        .prepare_cached(
            "SELECT i.pages,p.raw FROM pdf_index i
             LEFT JOIN pdf_pages p ON p.attachment_id=i.attachment_id AND p.page=?4
             WHERE i.attachment_id=?1 AND i.digest=?2 AND i.revision=?3
               AND i.state IN ('ready','blank')",
        )
        .map_err(storage)?;
    let info = sql
        .query_row(
            (
                source.attachment_id,
                &source.sha256,
                REVISION,
                source.page as i64,
            ),
            |r| Ok((r.get::<_, u32>(0)?, r.get::<_, Option<String>>(1)?)),
        )
        .optional()
        .map_err(storage)?;
    let Some((count, page)) = info else {
        return Ok(true);
    };
    if count > 0 && source.page > count as usize {
        return Ok(false);
    }
    Ok(source.range.as_ref().is_none_or(|r| {
        page.as_ref().is_some_and(|raw| {
            raw.chars()
                .skip(r.start)
                .take(r.len())
                .eq(source.quote.chars())
        })
    }))
}

pub(crate) fn read(row: &Row<'_>) -> Result<(SavedEvidence, i64)> {
    let invalid = || storage(StorageError::InvalidField("PDF evidence"));
    let start = row.get::<_, Option<u32>>("start").map_err(storage)?;
    let stop = row.get::<_, Option<u32>>("stop").map_err(storage)?;
    let bounds: Option<String> = row.get("bounds").map_err(storage)?;
    let source = Evidence {
        attachment_id: row.get("attachment_id").map_err(storage)?,
        sha256: row.get("digest").map_err(storage)?,
        page: row.get::<_, u32>("page").map_err(storage)? as usize,
        printed_page: row.get("printed").map_err(storage)?,
        range: match (start, stop) {
            (Some(a), Some(b)) => Some(a as usize..b as usize),
            (None, None) => None,
            _ => return Err(invalid()),
        },
        quote: row.get("quote").map_err(storage)?,
        bounds: bounds
            .map(|b| serde_json::from_str(&b))
            .transpose()
            .map_err(|_| invalid())?,
    };
    if !source.valid() {
        return Err(invalid());
    }
    Ok((
        SavedEvidence {
            field: FieldId(row.get("field_id").map_err(storage)?),
            source,
            name: row.get("name").map_err(storage)?,
            stale: false,
        },
        row.get("revision").map_err(storage)?,
    ))
}

// Live worksheet entries and independent snapshots share the same rules for
// malformed coordinates, out-of-date rendering and changed files.
pub(crate) fn checked_row(
    db: &Connection,
    row: &Row<'_>,
    work: ReferenceId,
    files: &mut HashMap<i64, Option<String>>,
) -> Result<SavedEvidence> {
    let (mut saved, revision) = read(row)?;
    let id = saved.source.attachment_id;
    // Unavailable or inaccessible files leave their original quotes
    // intact but must not produce a navigable link.
    let digest = files.entry(id).or_insert_with(|| {
        attachments::load(db, id)
            .ok()
            .filter(|a| a.work_id == work)
            .and_then(|a| fingerprint(&a).ok())
    });
    saved.stale = revision != REVISION
        || digest.as_ref() != Some(&saved.source.sha256)
        || !matches_page(db, &saved.source)?;
    Ok(saved)
}

pub(super) fn list(store: &SqliteStore, member: &ResearchEvent) -> Result<Vec<SavedEvidence>> {
    let db = store.db.unchecked_transaction().map_err(storage)?;
    let work = owner(&db, member.report)?;
    if member.action == ResearchAction::Removed
        || latest(&db, member.project, member.report)?.as_ref() != Some(member)
    {
        return Err(Error::Conflict);
    }
    let mut sql = db
        .prepare_cached(
            "SELECT * FROM research_evidence WHERE project_id=?1 AND token=?2 ORDER BY id",
        )
        .map_err(storage)?;
    let mut rows = sql
        .query((member.project.0, member.report.0))
        .map_err(storage)?;
    let mut result = Vec::new();
    let mut files = HashMap::new();
    while let Some(row) = rows.next().map_err(storage)? {
        result.push(checked_row(&db, row, work, &mut files)?);
    }
    Ok(result)
}

pub(crate) type Stamp = (std::path::PathBuf, u64, Option<std::time::SystemTime>);

// Recheck after acquiring the writer and again before committing. A file
// may be replaced while hashing, waiting for the lock or saving a note.
pub(crate) fn require_stamp(path: &std::path::Path, observed: &Stamp) -> Result<()> {
    if &attachments::source_stamp(path).map_err(storage)? != observed {
        return Err(Error::Conflict);
    }
    Ok(())
}

pub(crate) fn verify_source(
    store: &SqliteStore,
    member: &ResearchEvent,
    source: &Evidence,
) -> Result<(Attachment, Stamp)> {
    if !source.valid() {
        return Err(Error::InvalidValue);
    }
    let file = attachments::load(&store.db, source.attachment_id).map_err(storage)?;
    let stamp = attachments::source_stamp(&file.path).map_err(storage)?;
    if file.work_id != owner(&store.db, member.report)?
        || fingerprint(&file).map_err(storage)? != source.sha256
    {
        return Err(Error::Conflict);
    }
    Ok((file, stamp))
}

pub(super) fn save(
    store: &mut SqliteStore,
    member: &ResearchEvent,
    field: &Field,
    previous: &Observation,
    value: Cell,
    source: Evidence,
) -> Result<()> {
    if value == Cell::Empty {
        return Err(Error::InvalidValue);
    }
    let (file, stamp) = verify_source(store, member, &source)?;
    write(store, |tx| {
        require_stamp(&file.path, &stamp)?;
        if owner(tx, member.report)? != file.work_id
            || attachments::load(tx, file.id).map_err(storage)? != file
            || !matches_page(tx, &source)?
        {
            return Err(Error::Conflict);
        }
        super::cells::update(tx, member, field, previous, value)?;
        let start = source.range.as_ref().map(|r| r.start as i64);
        let stop = source.range.as_ref().map(|r| r.end as i64);
        let bounds = source
            .bounds
            .map(|b| serde_json::to_string(&b))
            .transpose()
            .map_err(|_| Error::InvalidValue)?;
        tx.execute(
            "INSERT INTO research_evidence(
              project_id,token,field_id,attachment_id,name,digest,revision,
              page,printed,start,stop,quote,bounds)
           SELECT ?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13
           WHERE NOT EXISTS(SELECT 1 FROM research_evidence
              WHERE project_id=?1 AND token=?2 AND field_id=?3 AND attachment_id=?4
                AND digest=?6 AND revision=?7 AND page=?8 AND printed IS ?9
                AND start IS ?10 AND stop IS ?11 AND quote=?12 AND bounds IS ?13)",
            params![
                member.project.0,
                member.report.0,
                field.id.0,
                file.id,
                file.name,
                source.sha256,
                REVISION,
                source.page as i64,
                source.printed_page,
                start,
                stop,
                source.quote,
                bounds
            ],
        )
        .map_err(storage)?;
        require_stamp(&file.path, &stamp)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replacement_while_waiting_for_the_writer_invalidates_a_verified_selection() -> Result<()> {
        let file = tempfile::NamedTempFile::new().map_err(storage)?;
        std::fs::write(file.path(), b"%PDF-1.7\nold").map_err(storage)?;
        let path = file.path().to_path_buf();
        let stamp = attachments::source_stamp(&path).map_err(storage)?;
        require_stamp(&path, &stamp)?;
        std::fs::write(&path, b"%PDF-1.7\nreplacement").map_err(storage)?;
        assert!(matches!(require_stamp(&path, &stamp), Err(Error::Conflict)));
        Ok(())
    }
}

impl SqliteStore {
    /// List the exact evidence rows a value change would remove. This preview
    /// never opens a PDF. The eventual update still requires the observed
    /// revision, including changes made after the preview.
    pub fn evidence_pages(
        &self,
        member: &ResearchEvent,
        field: &Field,
    ) -> Result<Vec<(String, u32)>> {
        if field.project != member.project {
            return Err(Error::Conflict);
        }
        let mut sql = self
            .db
            .prepare_cached(
                "SELECT name,page FROM research_evidence
             WHERE project_id=?1 AND token=?2 AND field_id=?3 ORDER BY id",
            )
            .map_err(storage)?;
        sql.query_map((member.project.0, member.report.0, field.id.0), |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .map_err(storage)?
        .collect::<rusqlite::Result<Vec<_>>>()
        .map_err(storage)
    }
}
