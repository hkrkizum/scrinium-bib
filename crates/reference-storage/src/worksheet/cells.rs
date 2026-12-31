//! Shared cell decoding and optimistic update within the caller's transaction.
use super::fields;
use crate::{
    StorageError,
    research::{Error, Result, latest, require_active, storage},
};
use reference_domain::{
    research::{ResearchAction, ResearchEvent},
    worksheet::{Cell, Field, Observation},
};
use rusqlite::{Row, Transaction};
pub(super) fn observation(row: &Row<'_>) -> Result<Observation> {
    let revision = row.get("revision").map_err(storage)?;
    let Some(state) = row.get::<_, Option<String>>("state").map_err(storage)? else {
        return Ok(Observation {
            value: Cell::Empty,
            revision,
        });
    };
    let raw: Option<String> = row.get("raw").map_err(storage)?;
    let value = match (state.as_str(), raw) {
        ("missing", None) => Cell::Missing,
        ("na", None) => Cell::NotApplicable,
        ("value", Some(s)) => Cell::Value(s),
        _ => return Err(storage(StorageError::InvalidField("research value"))),
    };
    Ok(Observation { value, revision })
}

pub(super) fn update(
    tx: &Transaction<'_>,
    member: &ResearchEvent,
    field: &Field,
    previous: &Observation,
    value: Cell,
) -> Result<()> {
    let (project, report) = (member.project, member.report);
    require_active(tx, report)?;
    if project != field.project
        || member.action == ResearchAction::Removed
        || latest(tx, project, report)?.as_ref() != Some(member)
        || !fields::read(tx, project)?.contains(field)
    {
        return Err(Error::Conflict);
    }
    let key = (project.0, report.0, field.id.0);
    let actual = {
        let mut sql = tx
            .prepare_cached(
                "SELECT revision,state,raw FROM research_observation_revisions
                 LEFT JOIN research_cells USING(project_id,token,field_id)
                 WHERE project_id=?1 AND token=?2 AND field_id=?3",
            )
            .map_err(storage)?;
        let mut rows = sql.query(key).map_err(storage)?;
        rows.next()
            .map_err(storage)?
            .map(observation)
            .transpose()?
            .unwrap_or_default()
    };
    if &actual != previous {
        return Err(Error::Conflict);
    }
    if !fields::accepts(tx, &field.spec, &value)? {
        return Err(Error::InvalidValue);
    }
    let (state, raw) = match value {
        Cell::Empty => {
            tx.execute(
                "DELETE FROM research_cells WHERE project_id=?1 AND token=?2 AND field_id=?3",
                key,
            )
            .map_err(storage)?;
            return Ok(());
        }
        Cell::Missing => ("missing", None),
        Cell::NotApplicable => ("na", None),
        Cell::Value(s) => ("value", Some(s)),
    };
    tx.execute(
        "INSERT INTO research_cells(project_id,token,field_id,state,raw) VALUES(?1,?2,?3,?4,?5)
         ON CONFLICT(project_id,token,field_id) DO UPDATE
         SET state=excluded.state,raw=excluded.raw",
        (project.0, report.0, field.id.0, state, raw),
    )
    .map_err(storage)?;
    Ok(())
}
