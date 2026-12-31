//! SQLite adapter for template creation, project-specific observations and layouts.
mod cells;
pub(crate) mod evidence;
pub(crate) mod fields;
pub(crate) mod views;

use crate::{
    SqliteStore, StorageError,
    research::{self, Error, Result, project_exists, storage, write},
};
use reference_application::{ThemeEdit, WorksheetStore};
use reference_domain::{
    research::{ProjectId, ProjectSpec, ReportId, ResearchEvent, ResearchProject},
    worksheet::{
        Cell, Cells, Column, Evidence, Field, FieldId, FieldSpec, Observation, Revisions,
        SavedEvidence, View, ViewSpec,
    },
};
use rusqlite::params_from_iter;
use std::collections::BTreeMap;

fn save_definition(
    tx: &rusqlite::Transaction<'_>,
    project: ProjectId,
    previous: Option<&Field>,
    spec: FieldSpec,
) -> Result<Field> {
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
        write(self, |tx| save_definition(tx, project, previous, spec))
    }

    fn assign_theme(
        &mut self,
        project: ProjectId,
        edit: &ThemeEdit<'_>,
        expected: Option<&reference_domain::project::ProjectRevision>,
    ) -> Result<Field> {
        use reference_domain::worksheet::FieldKind;
        let ThemeEdit {
            field,
            name,
            members,
            label,
            revisions,
        } = *edit;
        let name = name.trim();
        if members.is_empty() || label.trim().is_empty() {
            return Err(Error::InvalidValue);
        }
        write(self, |tx| {
            if let Some(input) = expected {
                research::verify_content(tx, project, &input.content)?;
                let reports: Vec<_> = input.content.keys().copied().collect();
                if project != input.project
                    || fields::read(tx, project)? != input.fields
                    || views::read(tx, project, &input.fields)? != input.views
                    || observations(tx, project, &reports, &input.fields)?.1 != input.revisions
                {
                    return Err(Error::Conflict);
                }
            }
            let field = match field {
                Some(f)
                    if f.project == project && f.spec.kind == FieldKind::Text && !f.spec.hidden =>
                {
                    f.clone()
                }
                Some(_) => return Err(Error::InvalidValue),
                None => save_definition(tx, project, None, FieldSpec::new(name, FieldKind::Text))?,
            };
            for member in members {
                cells::update(
                    tx,
                    member,
                    &field,
                    &Observation {
                        value: Cell::Empty,
                        revision: revisions
                            .get(&(member.report, field.id))
                            .copied()
                            .unwrap_or_default(),
                    },
                    Cell::Value(label.trim().into()),
                )?;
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

    fn observations(&self, project: ProjectId, reports: &[ReportId]) -> Result<(Cells, Revisions)> {
        let tx = self.db.unchecked_transaction().map_err(storage)?;
        project_exists(&tx, project)?;
        observations(&tx, project, reports, &fields::read(&tx, project)?)
    }

    fn set_cell(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Observation,
        value: Cell,
    ) -> Result<()> {
        write(self, |tx| cells::update(tx, member, field, previous, value))
    }

    fn save_evidence(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Observation,
        value: Cell,
        source: Evidence,
    ) -> Result<()> {
        evidence::save(self, member, field, previous, value, source)
    }
    fn evidence(&self, member: &ResearchEvent) -> Result<Vec<SavedEvidence>> {
        evidence::list(self, member)
    }
}

pub(crate) fn observations(
    tx: &rusqlite::Connection,
    project: ProjectId,
    reports: &[ReportId],
    fields: &[Field],
) -> Result<(Cells, Revisions)> {
    let specs: BTreeMap<_, _> = fields.iter().map(|f| (f.id, &f.spec)).collect();
    let mut cells = Cells::new();
    let mut revisions = Revisions::new();
    // Bound parameters, never literal tokens. Fetch sparse data in one
    // query per page, excluding inactive reports on the same snapshot.
    for batch in reports.chunks(500) {
        let params = std::iter::once(project.0).chain(batch.iter().map(|id| id.0));
        let placeholders = std::iter::repeat_n("?", batch.len())
            .collect::<Vec<_>>()
            .join(",");
        let mut sql = tx
                .prepare_cached(&format!(
                    "SELECT r.token,r.field_id,r.revision,state,raw FROM research_observation_revisions r
                 LEFT JOIN research_cells USING(project_id,token,field_id)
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
            let Observation { value, revision } = cells::observation(row)?;
            revisions.insert((report, field), revision);
            if value == Cell::Empty {
                continue;
            }
            if !specs.get(&field).is_some_and(|s| s.accepts(&value)) {
                return Err(storage(StorageError::InvalidField("research value")));
            }
            cells.insert((report, field), value);
        }
    }
    Ok((cells, revisions))
}
