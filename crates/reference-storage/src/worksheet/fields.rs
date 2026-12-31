//! Field definitions use stable IDs. Type changes validate all observations,
//! including temporarily detached and retired reports, without rewriting data.
use crate::{
    StorageError,
    research::{Error, Result, require_active, storage},
};
use reference_domain::{
    citation_token,
    research::{ProjectId, ReportId},
    worksheet::{Cell, Field, FieldId, FieldKind, FieldSpec},
};
use rusqlite::{Connection, Transaction};

fn kind_name(kind: FieldKind) -> &'static str {
    match kind {
        FieldKind::Text => "text",
        FieldKind::Number => "number",
        FieldKind::Single => "single",
        FieldKind::Multiple => "multiple",
        FieldKind::Date => "date",
        FieldKind::Check => "check",
        FieldKind::Url => "url",
        FieldKind::Reference => "reference",
    }
}

pub(crate) fn read(db: &Connection, project: ProjectId) -> Result<Vec<Field>> {
    let mut sql = db
        .prepare_cached("SELECT * FROM research_fields WHERE project_id=?1 ORDER BY position,id")
        .map_err(storage)?;
    let mut rows = sql.query([project.0]).map_err(storage)?;
    let mut fields = Vec::new();
    let invalid = || storage(StorageError::InvalidField("research field"));
    while let Some(row) = rows.next().map_err(storage)? {
        let kind = match row.get::<_, String>("kind").map_err(storage)?.as_str() {
            "text" => FieldKind::Text,
            "number" => FieldKind::Number,
            "single" => FieldKind::Single,
            "multiple" => FieldKind::Multiple,
            "date" => FieldKind::Date,
            "check" => FieldKind::Check,
            "url" => FieldKind::Url,
            "reference" => FieldKind::Reference,
            _ => return Err(invalid()),
        };
        let choices = serde_json::from_str(&row.get::<_, String>("choices").map_err(storage)?)
            .map_err(|_| invalid())?;
        let spec = FieldSpec {
            kind,
            choices,
            name: row.get("name").map_err(storage)?,
            description: row.get("description").map_err(storage)?,
            unit: row.get("unit").map_err(storage)?,
            position: row.get("position").map_err(storage)?,
            hidden: row.get("hidden").map_err(storage)?,
        };
        if !spec.is_valid() {
            return Err(invalid());
        }
        fields.push(Field {
            project,
            id: FieldId(row.get("id").map_err(storage)?),
            revision: row.get("revision").map_err(storage)?,
            spec,
        });
    }
    Ok(fields)
}

pub(super) fn accepts(db: &Connection, spec: &FieldSpec, value: &Cell) -> Result<bool> {
    if !spec.accepts(value) {
        return Ok(false);
    }
    if let (FieldKind::Reference, Cell::Value(id)) = (spec.kind, value) {
        let target = ReportId(citation_token(id).ok_or(Error::InvalidValue)?);
        match require_active(db, target) {
            Ok(()) => (),
            Err(Error::NotFound) => return Ok(false),
            Err(err) => return Err(err),
        }
    }
    Ok(true)
}

fn check_conversion(tx: &Transaction<'_>, old: &Field, new: &FieldSpec) -> Result<()> {
    if old.spec.kind == new.kind && old.spec.choices == new.choices {
        return Ok(());
    }
    let mut sql = tx
        .prepare_cached(
            "SELECT raw FROM research_cells WHERE project_id=?1 AND field_id=?2 AND state='value'",
        )
        .map_err(storage)?;
    let mut rows = sql.query((old.project.0, old.id.0)).map_err(storage)?;
    let mut count = 0;
    while let Some(row) = rows.next().map_err(storage)? {
        if !accepts(tx, new, &Cell::Value(row.get(0).map_err(storage)?))? {
            count += 1;
        }
    }
    if count != 0 {
        return Err(Error::Incompatible(count));
    }
    Ok(())
}

pub(super) fn save(
    tx: &Transaction<'_>,
    project: ProjectId,
    previous: Option<&Field>,
    spec: FieldSpec,
) -> Result<Field> {
    if !spec.is_valid() {
        return Err(Error::InvalidValue);
    }
    if let Some(old) = previous {
        let mut fields = read(tx, project)?;
        let index = fields
            .iter()
            .position(|f| f == old)
            .ok_or(Error::Conflict)?;
        // Changing a checkbox to text must not invalidate a saved predicate.
        if old.spec.kind != spec.kind {
            let views = super::views::read(tx, project, &fields)?;
            fields[index].spec = spec.clone();
            if views.iter().any(|v| !v.spec.is_valid(&fields)) {
                return Err(Error::InvalidValue);
            }
        }
    }
    let exists = tx
        .prepare_cached("SELECT 1 FROM research_fields WHERE project_id=?1 AND name=?2 AND id!=?3")
        .and_then(|mut sql| sql.exists((project.0, &spec.name, previous.map_or(0, |f| f.id.0))))
        .map_err(storage)?;
    if exists {
        return Err(Error::DuplicateName);
    }
    let kind = kind_name(spec.kind);
    let choices = serde_json::to_string(&spec.choices).map_err(|_| Error::InvalidValue)?;
    let (id, revision) = if let Some(old) = previous {
        check_conversion(tx, old, &spec)?;
        let updated = tx
            .execute(
                "UPDATE research_fields SET revision=revision+1,name=?2,kind=?3,unit=?4,
             choices=?5,description=?6,position=?7,hidden=?8
             WHERE project_id=?1 AND id=?9 AND revision=?10",
                (
                    project.0,
                    &spec.name,
                    kind,
                    &spec.unit,
                    choices,
                    &spec.description,
                    spec.position,
                    spec.hidden,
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
                "INSERT INTO research_fields(project_id,name,kind,unit,choices,
             description,position,hidden)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8) RETURNING id",
                (
                    project.0,
                    &spec.name,
                    kind,
                    &spec.unit,
                    choices,
                    &spec.description,
                    spec.position,
                    spec.hidden,
                ),
                |row| row.get(0),
            )
            .map_err(storage)?;
        (FieldId(id), 1)
    };
    Ok(Field {
        project,
        id,
        revision,
        spec,
    })
}
