//! Project-local typed values are shared by every layout, including after restore.
mod support;
use reference_application::{Library, ResearchError};
use reference_domain::{
    research::{ProjectSpec, ReportId},
    worksheet::{Cell, Column, FieldId, FieldKind, FieldSpec, ViewKind, ViewSpec},
};
use reference_storage::SqliteStore;
use support::{TestResult, fixtures};

fn project(name: &str) -> TestResult<ProjectSpec> {
    ProjectSpec::new(name, "Question").ok_or("fixture".into())
}

fn seed(lib: &mut Library<SqliteStore>) -> TestResult<Vec<ReportId>> {
    for item in fixtures()? {
        lib.register(&item.id, &item.bibliography())?;
    }
    lib.list()?
        .iter()
        .map(|row| ReportId::of(&row.citation_key).ok_or("fixture".into()))
        .collect()
}

#[test]
fn at02_layouts_share_values_through_restart_backup_and_deletion() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("live");
    let mut lib = Library::new(SqliteStore::open(&path)?);
    let ids = seed(&mut lib)?;
    let mut table = ViewSpec::new("Evidence", ViewKind::Table);
    let placeholder = Column::Field(FieldId(0));
    table.columns.insert(0, (placeholder, 82));
    table.filter = "12".into();
    table.sort = vec![(placeholder, true), (Column::Year, false)];
    table.group = Some(Column::Decision);
    let mut matrix = table.clone();
    matrix.name = "Compare".into();
    matrix.kind = ViewKind::Matrix;
    let mut n = FieldSpec::new("Participants", FieldKind::Number);
    n.unit = "people".into();
    n.description = "Analysed".into();
    n.position = 10;
    let trial = lib.start_research_project(
        project("Study")?,
        &ids,
        std::slice::from_ref(&n),
        &[table.clone(), matrix.clone()],
    )?;
    let p = trial.id;
    let fields = lib.research_fields(p)?;
    assert_eq!(fields.len(), 1);
    let field = &fields[0];
    assert_eq!(field.spec, n);
    for spec in [&mut table, &mut matrix] {
        let col = Column::Field(field.id);
        spec.columns[0].0 = col;
        spec.sort[0].0 = col;
    }
    let views = lib.research_views(p)?;
    assert_eq!(views[0].spec, table);
    assert_eq!(views[1].spec, matrix);
    let rows = lib.research_rows(p, None, 10)?;
    for (row, next) in
        rows.iter()
            .zip([Cell::Value("0".into()), Cell::Missing, Cell::NotApplicable])
    {
        lib.set_research_cell(&row.latest, field, &Default::default(), next)?;
    }
    let identifier = rows[0].latest.report;
    let values = lib.research_cells(p, &ids)?;
    assert_eq!(values[&(identifier, field.id)], Cell::Value("0".into()));
    assert_eq!(values[&(rows[1].latest.report, field.id)], Cell::Missing);
    assert_eq!(
        values[&(rows[2].latest.report, field.id)],
        Cell::NotApplicable
    );
    lib.set_research_cell(
        &rows[0].latest,
        field,
        &lib.research_observation(&rows[0].latest, field)?,
        Cell::Value("120".into()),
    )?;
    drop(lib);
    let saved = SqliteStore::open_existing(&path)?;
    let archive = dir.path().join("archive");
    saved.automatic_backup(&archive)?;
    let restored = SqliteStore::restore_from(&archive, dir.path().join("restored"))?;
    let full = dir.path().join("full");
    saved.full_backup(&full, false, |_, _| {})?;
    let complete = SqliteStore::restore_from(&full, dir.path().join("restored-full"))?;
    for location in [&path, &restored.database, &complete.database] {
        let mut lib = Library::new(SqliteStore::open_existing(location)?);
        assert_eq!(lib.research_fields(p)?, fields);
        assert_eq!(lib.research_views(p)?, views);
        let cells = lib.research_cells(p, &ids)?;
        assert_eq!(cells[&(identifier, field.id)], Cell::Value("120".into()));
        for view in lib.research_views(p)? {
            let mut page = lib.research_rows(p, None, 10)?;
            view.spec.apply(&mut page, &fields, &cells);
            assert_eq!(page, [rows[0].clone()]);
            lib.delete_research_view(&view)?;
        }
        assert!(lib.research_views(p)?.is_empty());
        assert_eq!(lib.research_cells(p, &ids)?, cells);
        assert_eq!(lib.research_rows(p, None, 10)?, rows);
    }
    Ok(())
}

#[test]
fn retyping_never_discards_incompatible_values_including_removed_reports() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(dir.path().join("live"))?);
    let ids = seed(&mut lib)?;
    let spec = FieldSpec::new("Original", FieldKind::Text);
    let p = lib
        .start_research_project(project("Review")?, &ids, std::slice::from_ref(&spec), &[])?
        .id;
    let field = lib.research_fields(p)?.remove(0);
    let rows = lib.research_rows(p, None, 10)?;
    for (row, raw) in rows.iter().zip(["n=120", "unknown", "12"]) {
        lib.set_research_cell(
            &row.latest,
            &field,
            &Default::default(),
            Cell::Value(raw.into()),
        )?;
    }
    let previous = lib.research_cells(p, &ids)?;
    let hidden = rows[1].latest.report;
    lib.remove_report(&rows[1].latest)?;
    let mut proposed = FieldSpec::new("Number", FieldKind::Number);
    assert!(matches!(
        lib.save_research_field(p, Some(&field), proposed.clone()),
        Err(ResearchError::Incompatible(2))
    ));
    assert_eq!(lib.research_fields(p)?, std::slice::from_ref(&field));
    assert_eq!(lib.past_reports(p)?, [hidden]);
    assert_eq!(lib.research_cells(p, &ids)?.len(), 2);
    assert_eq!(lib.add_reports(p, &[hidden])?, 1);
    assert!(lib.past_reports(p)?.is_empty());
    assert_eq!(lib.research_cells(p, &ids)?, previous);
    let rows = lib.research_rows(p, None, 10)?;
    for row in &rows[..2] {
        lib.set_research_cell(
            &row.latest,
            &field,
            &lib.research_observation(&row.latest, &field)?,
            Cell::Missing,
        )?;
    }
    proposed.hidden = true;
    let converted = lib.save_research_field(p, Some(&field), proposed.clone())?;
    assert_eq!(converted.id, field.id);
    assert!(converted.spec.hidden);
    assert_eq!(
        lib.research_cells(p, &ids)?[&(rows[2].latest.report, field.id)],
        Cell::Value("12".into())
    );
    assert!(matches!(
        lib.set_research_cell(
            &rows[2].latest,
            &converted,
            &lib.research_observation(&rows[2].latest, &converted)?,
            Cell::Value("not numeric".into())
        ),
        Err(ResearchError::InvalidValue)
    ));
    assert!(matches!(
        lib.save_research_field(p, Some(&field), spec),
        Err(ResearchError::Conflict)
    ));
    assert!(matches!(
        lib.set_research_cell(
            &rows[0].latest,
            &field,
            &lib.research_observation(&rows[0].latest, &field)?,
            Cell::Value("10".into())
        ),
        Err(ResearchError::Conflict)
    ));
    Ok(())
}

#[test]
fn template_initialization_and_view_writes_are_atomic_and_project_scoped() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(dir.path().join("live"))?);
    let ids = seed(&mut lib)?;
    let mut view = ViewSpec::new("Board", ViewKind::Board);
    let spec = FieldSpec::new("Design", FieldKind::Text);
    view.group = Some(Column::Field(FieldId(1)));
    assert!(matches!(
        lib.start_research_project(
            project("P")?,
            &ids,
            std::slice::from_ref(&spec),
            std::slice::from_ref(&view)
        ),
        Err(ResearchError::InvalidValue)
    ));
    assert!(lib.research_projects()?.is_empty());
    view.group = Some(Column::Field(FieldId(0)));
    let mut bad = ids.clone();
    bad.push(ReportId([42; 16]));
    assert!(matches!(
        lib.start_research_project(
            project("P")?,
            &bad,
            std::slice::from_ref(&spec),
            std::slice::from_ref(&view)
        ),
        Err(ResearchError::NotFound)
    ));
    assert!(lib.research_projects()?.is_empty());
    let first = lib
        .start_research_project(
            project("P")?,
            &ids,
            std::slice::from_ref(&spec),
            std::slice::from_ref(&view),
        )?
        .id;
    let second = lib
        .start_research_project(project("Q")?, &ids, std::slice::from_ref(&spec), &[view])?
        .id;
    let field = lib.research_fields(first)?.remove(0);
    let old = lib.research_views(first)?.remove(0);
    let others = lib.research_views(second)?;
    assert_ne!(old.spec.group, others[0].spec.group);
    assert!(
        lib.save_research_view(second, None, old.spec.clone())
            .is_err()
    );
    assert!(
        lib.save_research_field(second, Some(&field), spec.clone())
            .is_err()
    );
    assert!(matches!(
        lib.save_research_field(first, None, spec),
        Err(ResearchError::DuplicateName)
    ));
    let new = lib.save_research_field(first, None, FieldSpec::new("Link", FieldKind::Reference))?;
    assert_eq!(lib.research_views(second)?, others);
    let saved = lib.research_views(first)?.remove(0);
    assert_eq!(
        saved.spec.columns.last(),
        Some(&(Column::Field(new.id), 160))
    );
    assert!(matches!(
        lib.delete_research_view(&old),
        Err(ResearchError::Conflict)
    ));
    assert!(matches!(
        lib.save_research_view(first, Some(&old), old.spec.clone()),
        Err(ResearchError::Conflict)
    ));
    let mut changed = saved.spec.clone();
    changed.name = "Progress".into();
    let renamed = lib.save_research_view(first, Some(&saved), changed)?;
    assert_eq!(renamed.id, saved.id);
    assert_eq!(lib.research_views(first)?, [renamed]);

    let foreign_row = lib.research_rows(second, None, 1)?.remove(0);
    let row = lib.research_rows(first, None, 1)?.remove(0);
    let value = Cell::Value(ids[1].citation_id());
    assert!(
        lib.set_research_cell(
            &foreign_row.latest,
            &new,
            &Default::default(),
            value.clone()
        )
        .is_err()
    );
    assert!(
        lib.set_research_cell(
            &row.latest,
            &new,
            &Default::default(),
            Cell::Value(ReportId([42; 16]).citation_id())
        )
        .is_err()
    );
    lib.set_research_cell(&row.latest, &new, &Default::default(), value.clone())?;
    assert!(matches!(
        lib.set_research_cell(&row.latest, &new, &Default::default(), Cell::Missing),
        Err(ResearchError::Conflict)
    ));
    assert!(lib.research_cells(second, &ids)?.is_empty());
    lib.set_research_cell(
        &row.latest,
        &new,
        &lib.research_observation(&row.latest, &new)?,
        Cell::Empty,
    )?;
    assert!(lib.research_cells(first, &ids)?.is_empty());
    lib.remove_report(&row.latest)?;
    assert!(
        lib.set_research_cell(&row.latest, &new, &Default::default(), Cell::Missing)
            .is_err()
    );
    Ok(())
}

#[test]
fn explicit_theme_confirmation_is_atomic_and_respects_cells_and_decisions() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("themes");
    let mut lib = Library::new(SqliteStore::open(&path)?);
    let ids = seed(&mut lib)?;
    let id = lib
        .start_research_project(
            project("Topic")?,
            &ids,
            &[],
            &[ViewSpec::new("All", ViewKind::Table)],
        )?
        .id;
    let rows = lib.research_rows(id, None, 20)?;
    let members: Vec<_> = rows.iter().map(|r| r.latest.clone()).collect();
    let revisions = Default::default();
    assert!(
        lib.assign_theme(id, None, "Topic", &members, " ", &revisions)
            .is_err()
    );
    assert!(lib.research_fields(id)?.is_empty());
    let field = lib.assign_theme(id, None, "Topic", &members[1..], "Exercise", &revisions)?;
    assert!(
        lib.research_views(id)?[0]
            .spec
            .columns
            .contains(&(Column::Field(field.id), 160))
    );
    assert!(
        lib.assign_theme(id, Some(&field), "Topic", &members, "Sleep", &revisions)
            .is_err()
    );
    let values = lib.research_cells(id, &ids)?;
    assert!(!values.contains_key(&(members[0].report, field.id)));
    assert_eq!(
        values[&(members[1].report, field.id)],
        Cell::Value("Exercise".into())
    );
    assert_eq!(lib.research_rows(id, None, 20)?, rows);
    lib.assign_theme(
        id,
        Some(&field),
        "Topic",
        &members[..1],
        "Sleep",
        &revisions,
    )?;
    lib.set_research_cell(
        &members[0],
        &field,
        &lib.research_observation(&members[0], &field)?,
        Cell::Missing,
    )?;
    assert!(
        lib.assign_theme(
            id,
            Some(&field),
            "Topic",
            &members[..1],
            "Override",
            &revisions
        )
        .is_err()
    );
    assert!(
        lib.assign_theme(
            id,
            None,
            "New",
            &[members[0].clone(), members[0].clone()],
            "X",
            &revisions,
        )
        .is_err()
    );
    let member = &members[0];
    lib.set_research_cell(
        member,
        &field,
        &lib.research_observation(member, &field)?,
        Cell::Empty,
    )?;
    assert!(matches!(
        lib.assign_theme(
            id,
            Some(&field),
            "Topic",
            &members[..1],
            "Override",
            &revisions
        ),
        Err(ResearchError::Conflict)
    ));
    let observed = lib.research_observation(member, &field)?;
    let revisions = [((member.report, field.id), observed.revision)]
        .into_iter()
        .collect();
    lib.assign_theme(
        id,
        Some(&field),
        "Topic",
        &members[..1],
        "Confirmed",
        &revisions,
    )?;
    assert_eq!(lib.research_fields(id)?, [field]);
    Ok(())
}

#[test]
fn proposals_require_unchanged_inputs_even_when_only_one_member_is_labelled() -> TestResult {
    use reference_application::ThemeEdit;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("proposals");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let ids = seed(&mut library)?;
    let id = library
        .start_research_project(project("Study")?, &ids, &[], &[])?
        .id;
    let before = library.research_snapshot(id)?;
    let member = &before.rows[0].latest;
    let mut second = Library::new(SqliteStore::open(&path)?);
    let other = second
        .list()?
        .into_iter()
        .find(|p| p.id == before.rows[1].work)
        .ok_or("other")?;
    let mut changed = other.bibliography.clone();
    changed.abstract_text = Some("Replacement text on a different topic".into());
    second.edit(&other, &changed)?;
    let request = ThemeEdit {
        field: None,
        name: "Theme",
        members: std::slice::from_ref(member),
        label: "Topic",
        revisions: &before.revisions,
    };
    assert!(matches!(
        library.confirm_theme(id, &request, &before.revision()),
        Err(ResearchError::Conflict)
    ));
    assert!(library.research_fields(id)?.is_empty());
    let fresh = library.research_snapshot(id)?;
    let mut empty = fresh.revision();
    empty.content.clear();
    assert!(library.confirm_theme(id, &request, &empty).is_err());
    let mut unrelated = fresh.revision();
    unrelated.content.remove(&member.report);
    assert!(library.confirm_theme(id, &request, &unrelated).is_err());
    library.confirm_theme(id, &request, &fresh.revision())?;
    Ok(())
}

#[test]
fn a_new_report_or_changed_view_invalidates_a_computed_theme() -> TestResult {
    use reference_application::ThemeEdit;
    for change in ["member", "view", "label", "value"] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library");
        let mut lib = Library::new(SqliteStore::open(&path)?);
        let ids = seed(&mut lib)?;
        let id = lib
            .start_research_project(
                project("Study")?,
                &ids[..2],
                &[FieldSpec::new("Note", FieldKind::Text)],
                &[ViewSpec::new("Evidence", ViewKind::Themes)],
            )?
            .id;
        let before = lib.research_snapshot(id)?;
        let request = ThemeEdit {
            field: None,
            name: "Proposed",
            members: std::slice::from_ref(&before.rows[0].latest),
            label: "Topic",
            revisions: &before.revisions,
        };
        let mut other = Library::new(SqliteStore::open_existing(&path)?);
        match change {
            "member" => {
                other.add_reports(id, &ids[2..3])?;
            }
            "label" => {
                let work = other
                    .list()?
                    .into_iter()
                    .find(|w| w.id == before.rows[1].work)
                    .ok_or("work")?;
                other.edit_labeled(&work, &work.bibliography, "Renamed-Literature")?;
            }
            "view" => {
                let old = &before.views[0];
                let mut spec = old.spec.clone();
                spec.filter = "Updated".into();
                other.save_research_view(id, Some(old), spec)?;
            }
            _ => other.set_research_cell(
                &before.rows[1].latest,
                &before.fields[0],
                &Default::default(),
                Cell::Value("Updated".into()),
            )?,
        }
        assert!(
            matches!(
                lib.confirm_theme(id, &request, &before.revision()),
                Err(ResearchError::Conflict)
            ),
            "accepted stale {change}"
        );
        assert_eq!(lib.research_fields(id)?.len(), 1);
    }
    Ok(())
}
