//! SQLite adapter for template creation, project-specific observations and layouts.
mod evidence;
mod fields;
mod views;

use crate::{
    SqliteStore, StorageError,
    research::{self, Error, Result, latest, project_exists, require_active, storage, write},
};
use reference_application::WorksheetStore;
use reference_domain::{
    research::{ProjectId, ProjectSpec, ReportId, ResearchAction, ResearchEvent, ResearchProject},
    worksheet::{
        Cell, Cells, Column, Evidence, Field, FieldId, FieldSpec, SavedEvidence, View, ViewSpec,
    },
};
use rusqlite::{Row, Transaction, params_from_iter};
use std::collections::BTreeMap;

fn cell(row: &Row<'_>) -> Result<Cell> {
    let state: String = row.get("state").map_err(storage)?;
    let raw: Option<String> = row.get("raw").map_err(storage)?;
    match (state.as_str(), raw) {
        ("missing", None) => Ok(Cell::Missing),
        ("na", None) => Ok(Cell::NotApplicable),
        ("value", Some(s)) => Ok(Cell::Value(s)),
        _ => Err(storage(StorageError::InvalidField("research value"))),
    }
}

fn update(
    tx: &Transaction<'_>,
    member: &ResearchEvent,
    field: &Field,
    previous: &Cell,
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
                "SELECT state,raw FROM research_cells
             WHERE project_id=?1 AND token=?2 AND field_id=?3",
            )
            .map_err(storage)?;
        let mut rows = sql.query(key).map_err(storage)?;
        rows.next()
            .map_err(storage)?
            .map(cell)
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

impl WorksheetStore for SqliteStore {
    fn start(
        &mut self,
        spec: ProjectSpec,
        reports: &[ReportId],
        fields: &[FieldSpec],
        views: &[ViewSpec],
    ) -> Result<ResearchProject> {
        write(self, |tx| {
            let project = research::create_in(tx, spec)?;
            let saved = fields
                .iter()
                .map(|spec| fields::save(tx, project.id, None, spec.clone()))
                .collect::<Result<Vec<_>>>()?;
            for view in views {
                let layout = views::template(view.clone(), &saved)?;
                views::save(tx, project.id, &saved, None, layout)?;
            }
            research::enroll_in(tx, project.id, reports)?;
            Ok(project)
        })
    }

    fn fields(&self, project: ProjectId) -> Result<Vec<Field>> {
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        project_exists(&tx, project)?;
        fields::read(&tx, project)
    }

    fn save_field(
        &mut self,
        project: ProjectId,
        previous: Option<&Field>,
        spec: FieldSpec,
    ) -> Result<Field> {
        write(self, |tx| {
            project_exists(tx, project)?;
            let field = fields::save(tx, project, previous, spec)?;
            if previous.is_none() {
                let saved = fields::read(tx, project)?;
                for view in views::read(tx, project, &saved)? {
                    let mut spec = view.spec.clone();
                    spec.columns.push((Column::Field(field.id), 160));
                    views::save(tx, project, &saved, Some(&view), spec)?;
                }
            }
            Ok(field)
        })
    }

    fn views(&self, project: ProjectId) -> Result<Vec<View>> {
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        project_exists(&tx, project)?;
        views::read(&tx, project, &fields::read(&tx, project)?)
    }

    fn save_view(
        &mut self,
        project: ProjectId,
        previous: Option<&View>,
        spec: ViewSpec,
    ) -> Result<View> {
        write(self, |tx| {
            project_exists(tx, project)?;
            views::save(tx, project, &fields::read(tx, project)?, previous, spec)
        })
    }

    fn delete_view(&mut self, previous: &View) -> Result<()> {
        write(self, |tx| {
            let deleted = tx
                .execute(
                    "DELETE FROM research_views WHERE project_id=?1 AND id=?2 AND revision=?3",
                    (previous.project.0, previous.id.0, previous.revision),
                )
                .map_err(storage)?;
            if deleted != 1 {
                return Err(Error::Conflict);
            }
            Ok(())
        })
    }

    fn cells(&self, project: ProjectId, reports: &[ReportId]) -> Result<Cells> {
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        project_exists(&tx, project)?;
        let specs: BTreeMap<_, _> = fields::read(&tx, project)?
            .into_iter()
            .map(|f| (f.id, f.spec))
            .collect();
        let mut cells = Cells::new();
        // Bound parameters, never literal tokens. Fetch sparse data in one
        // query per page, excluding inactive reports on the same snapshot.
        for batch in reports.chunks(500) {
            let params = std::iter::once(project.0).chain(batch.iter().map(|id| id.0));
            let placeholders = std::iter::repeat_n("?", batch.len())
                .collect::<Vec<_>>()
                .join(",");
            let mut sql = tx
                .prepare_cached(&format!(
                    "SELECT r.token,r.field_id,r.state,r.raw FROM research_cells r
                 JOIN citation_ids c ON c.token=r.token
                 JOIN works w ON w.id=c.work_id
                 WHERE r.project_id=?1 AND r.token IN ({placeholders})
                   AND NOT EXISTS(SELECT 1 FROM trash WHERE work_id=w.id)
                   AND (SELECT action FROM research_events
                        WHERE project_id=?1 AND token=r.token
                        ORDER BY seq DESC LIMIT 1) <> 'remove'"
                ))
                .map_err(storage)?;
            let mut rows = sql.query(params_from_iter(params)).map_err(storage)?;
            while let Some(row) = rows.next().map_err(storage)? {
                let report = ReportId(row.get(0).map_err(storage)?);
                let field = FieldId(row.get(1).map_err(storage)?);
                let value = cell(row)?;
                if !specs.get(&field).is_some_and(|s| s.accepts(&value)) {
                    return Err(storage(StorageError::InvalidField("research value")));
                }
                cells.insert((report, field), value);
            }
        }
        Ok(cells)
    }

    fn set_cell(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Cell,
        value: Cell,
    ) -> Result<()> {
        write(self, |tx| update(tx, member, field, previous, value))
    }

    fn save_evidence(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Cell,
        value: Cell,
        source: Evidence,
    ) -> Result<()> {
        evidence::save(self, member, field, previous, value, source)
    }
    fn evidence(&self, member: &ResearchEvent) -> Result<Vec<SavedEvidence>> {
        evidence::list(self, member)
    }
}
