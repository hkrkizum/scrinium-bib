//! Persist column identities, independently of localized headings.
use crate::{
    StorageError,
    research::{Error, Result, storage},
};
use reference_domain::{
    research::{Decision, ProjectId},
    worksheet::{CellState, Column, Condition, Field, FieldId, View, ViewId, ViewKind, ViewSpec},
};
use rusqlite::{Connection, Transaction};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    columns: Vec<(i64, u16)>,
    sort: Vec<(i64, bool)>,
    group: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    condition: Option<(i64, String)>,
}

// The free-text column keeps its exact original bytes, including old filters
// which happen to spell a translated label.
fn encode(condition: Condition) -> (i64, String) {
    let code = match condition {
        Condition::Unreviewed => "unreviewed",
        Condition::Decision(Decision::Include) => "include",
        Condition::Decision(Decision::Exclude) => "exclude",
        Condition::Decision(Decision::Hold) => "hold",
        Condition::Cell(_, CellState::Empty) => "empty",
        Condition::Cell(_, CellState::Missing) => "missing",
        Condition::Cell(_, CellState::NotApplicable) => "na",
        Condition::Cell(_, CellState::Check(true)) => "true",
        Condition::Cell(_, CellState::Check(false)) => "false",
    };
    (key(condition.column()), code.into())
}

fn decode((id, code): (i64, String)) -> Result<Condition> {
    Ok(match (column(id), code.as_str()) {
        (Column::Decision, "unreviewed") => Condition::Unreviewed,
        (Column::Decision, "include") => Condition::Decision(Decision::Include),
        (Column::Decision, "exclude") => Condition::Decision(Decision::Exclude),
        (Column::Decision, "hold") => Condition::Decision(Decision::Hold),
        (Column::Field(id), "empty") => Condition::Cell(id, CellState::Empty),
        (Column::Field(id), "missing") => Condition::Cell(id, CellState::Missing),
        (Column::Field(id), "na") => Condition::Cell(id, CellState::NotApplicable),
        (Column::Field(id), "true") => Condition::Cell(id, CellState::Check(true)),
        (Column::Field(id), "false") => Condition::Cell(id, CellState::Check(false)),
        _ => return Err(storage(StorageError::InvalidField("research condition"))),
    })
}

// AUTOINCREMENT ensures all persisted user fields are positive.
fn key(column: Column) -> i64 {
    match column {
        Column::Title => 0,
        Column::Year => -1,
        Column::Decision => -2,
        Column::Field(id) => id.0,
    }
}

fn column(key: i64) -> Column {
    match key {
        0 => Column::Title,
        -1 => Column::Year,
        -2 => Column::Decision,
        n => Column::Field(FieldId(n)),
    }
}

// Resolve placeholders once, during project creation. After this point a
// column never changes identity when its field is renamed or reordered.
pub(super) fn template(mut spec: ViewSpec, fields: &[Field]) -> Result<ViewSpec> {
    let resolve = |id: FieldId| -> Result<FieldId> {
        let index = usize::try_from(id.0).map_err(|_| Error::InvalidValue)?;
        Ok(fields.get(index).ok_or(Error::InvalidValue)?.id)
    };
    if let Some(Condition::Cell(id, _)) = &mut spec.condition {
        *id = resolve(*id)?;
    }
    for col in spec
        .columns
        .iter_mut()
        .map(|(c, _)| c)
        .chain(spec.sort.iter_mut().map(|(c, _)| c))
        .chain(spec.group.iter_mut())
    {
        if let Column::Field(id) = col {
            *id = resolve(*id)?;
        }
    }
    Ok(spec)
}

pub(crate) fn read(db: &Connection, project: ProjectId, fields: &[Field]) -> Result<Vec<View>> {
    let mut sql = db
        .prepare_cached(
            "SELECT id,revision,name,kind,filter,layout FROM research_views
         WHERE project_id=?1 ORDER BY id",
        )
        .map_err(storage)?;
    let mut rows = sql.query([project.0]).map_err(storage)?;
    let mut views = Vec::new();
    let invalid = || storage(StorageError::InvalidField("research view"));
    while let Some(row) = rows.next().map_err(storage)? {
        let kind = match row.get::<_, String>("kind").map_err(storage)?.as_str() {
            "table" => ViewKind::Table,
            "board" => ViewKind::Board,
            "matrix" => ViewKind::Matrix,
            "dashboard" => ViewKind::Dashboard,
            "gallery" => ViewKind::Gallery,
            "network" => ViewKind::Network,
            "map" => ViewKind::Map,
            "themes" => ViewKind::Themes,
            "duplicates" => ViewKind::Duplicates,
            "priority" => ViewKind::Priority,
            _ => return Err(invalid()),
        };
        let layout: Layout =
            serde_json::from_str(&row.get::<_, String>("layout").map_err(storage)?)
                .map_err(|_| invalid())?;
        let spec = ViewSpec {
            kind,
            name: row.get("name").map_err(storage)?,
            filter: row.get("filter").map_err(storage)?,
            group: layout.group.map(column),
            condition: layout.condition.map(decode).transpose()?,
            sort: layout
                .sort
                .into_iter()
                .map(|(c, desc)| (column(c), desc))
                .collect(),
            columns: layout
                .columns
                .into_iter()
                .map(|(c, width)| (column(c), width))
                .collect(),
        };
        if !spec.is_valid(fields) {
            return Err(invalid());
        }
        views.push(View {
            project,
            id: ViewId(row.get("id").map_err(storage)?),
            revision: row.get("revision").map_err(storage)?,
            spec,
        });
    }
    Ok(views)
}

pub(super) fn save(
    tx: &Transaction<'_>,
    project: ProjectId,
    fields: &[Field],
    previous: Option<&View>,
    spec: ViewSpec,
) -> Result<View> {
    if !spec.is_valid(fields) {
        return Err(Error::InvalidValue);
    }
    if previous.is_some_and(|old| old.project != project) {
        return Err(Error::Conflict);
    }
    let exists = tx
        .prepare_cached("SELECT 1 FROM research_views WHERE project_id=?1 AND name=?2 AND id!=?3")
        .and_then(|mut sql| sql.exists((project.0, &spec.name, previous.map_or(0, |v| v.id.0))))
        .map_err(storage)?;
    if exists {
        return Err(Error::DuplicateName);
    }
    let kind = match spec.kind {
        ViewKind::Table => "table",
        ViewKind::Board => "board",
        ViewKind::Matrix => "matrix",
        ViewKind::Dashboard => "dashboard",
        ViewKind::Gallery => "gallery",
        ViewKind::Network => "network",
        ViewKind::Map => "map",
        ViewKind::Themes => "themes",
        ViewKind::Duplicates => "duplicates",
        ViewKind::Priority => "priority",
    };
    let layout = serde_json::to_string(&Layout {
        columns: spec
            .columns
            .iter()
            .map(|&(c, width)| (key(c), width))
            .collect(),
        sort: spec.sort.iter().map(|&(c, desc)| (key(c), desc)).collect(),
        group: spec.group.map(key),
        condition: spec.condition.map(encode),
    })
    .map_err(|_| Error::InvalidValue)?;
    let (id, revision) = if let Some(old) = previous {
        let updated = tx
            .execute(
                "UPDATE research_views SET revision=revision+1,name=?2,kind=?3,filter=?4,layout=?5
             WHERE project_id=?1 AND id=?6 AND revision=?7",
                (
                    project.0,
                    &spec.name,
                    kind,
                    &spec.filter,
                    layout,
                    old.id.0,
                    old.revision,
                ),
            )
            .map_err(storage)?;
        if updated != 1 {
            return Err(Error::Conflict);
        }
        (old.id, old.revision + 1)
    } else {
        let id = tx
            .query_row(
                "INSERT INTO research_views(project_id,name,kind,filter,layout)
             VALUES(?1,?2,?3,?4,?5) RETURNING id",
                (project.0, &spec.name, kind, &spec.filter, layout),
                |row| row.get(0),
            )
            .map_err(storage)?;
        (ViewId(id), 1)
    };
    Ok(View {
        project,
        id,
        revision,
        spec,
    })
}
