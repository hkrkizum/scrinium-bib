//! A project read carries its own definitions, current decisions and content.
mod support;
use reference_application::{Library, ResearchError};
use reference_domain::{
    Author,
    project::ProjectScope,
    research::{Assessment, Decision, ProjectId, ProjectSpec, ReportId, ResearchRow},
    worksheet::{
        Cell, CellState, Column, Condition, FieldId, FieldKind, FieldSpec, ViewKind, ViewSpec,
    },
};
use reference_storage::SqliteStore;
use std::path::Path;
use support::{TestResult, fixtures};

fn seed(path: &Path) -> TestResult<(Library<SqliteStore>, ProjectId, ResearchRow)> {
    let mut lib = Library::new(SqliteStore::open(path)?);
    let one = fixtures()?.into_iter().next().ok_or("fixture")?;
    let mut bib = one.bibliography();
    bib.title = "Sleep".into();
    lib.register(&one.id, &bib)?;
    let id = ReportId::of(&lib.list()?[0].citation_key).ok_or("id")?;
    let project = lib.start_research_project(
        ProjectSpec::new("Study", "").ok_or("spec")?,
        &[id],
        &[FieldSpec::new("Sample", FieldKind::Number)],
        &[ViewSpec::new("My view", ViewKind::Table)],
    )?;
    let row = lib.research_rows(project.id, None, 10)?.remove(0);
    Ok((lib, project.id, row))
}

#[test]
fn saved_filter_keeps_free_text_separate_from_decisions() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let (mut lib, project, row) = seed(&path)?;
    let first = lib.screen_report(
        &row.latest,
        Assessment::new(Decision::Include, "").ok_or("decision")?,
    )?;
    let mut spec = ViewSpec::new("Text", ViewKind::Map);
    let term = "\u{63a1}\u{7528}";
    spec.filter = term.into();
    lib.save_research_view(project, None, spec.clone())?;
    spec.name = "Primary".into();
    spec.condition = Some(Condition::Decision(Decision::Include));
    spec.filter.clear();
    lib.save_research_view(project, None, spec)?;
    let mut bib = lib.list()?.remove(0).bibliography;
    bib.title = format!("Literal {term} in the title");
    lib.register("other", &bib)?;
    let other = ReportId::of(&lib.list()?[1].citation_key).ok_or("other")?;
    lib.add_reports(project, &[other])?;
    drop(lib);

    let mut reader = Library::new(SqliteStore::open_existing(&path)?);
    let book = reader.research_snapshot(project)?;
    let free = &book.views[1].spec;
    let typed = &book.views[2].spec;
    assert_eq!(free.filter, term);
    assert_eq!(free.condition, None);
    assert_eq!(book.visible(free).len(), 1);
    assert_eq!(book.visible(free)[0].latest.report, other);
    assert_eq!(book.visible(typed).len(), 1);
    assert_eq!(book.visible(typed)[0].latest, first);
    assert_eq!(
        book.visible(typed),
        book.select(ProjectScope::Included, None)
    );
    assert_eq!(book.flow().screened.len(), 2);
    assert!(
        reader
            .research_selection(project, ProjectScope::All, Some(&[]))?
            .is_empty()
    );
    reader.remove_report(&first)?;
    assert!(
        reader
            .research_selection(
                project,
                ProjectScope::Included,
                Some(&[first.report, other])
            )?
            .is_empty()
    );
    assert!(matches!(
        reader.research_snapshot(ProjectId([0; 16])),
        Err(ResearchError::NotFound)
    ));
    Ok(())
}

#[test]
fn typed_filter_resolves_template_ids_and_survives_a_cleared_observation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let (mut lib, _, row) = seed(&path)?;
    let mut spec = ViewSpec::new("Flag", ViewKind::Matrix);
    spec.columns.push((Column::Field(FieldId(0)), 150));
    spec.condition = Some(Condition::Cell(FieldId(0), CellState::Check(false)));
    let id = lib
        .start_research_project(
            ProjectSpec::new("Other", "").ok_or("spec")?,
            &[row.latest.report],
            &[FieldSpec::new("Flag", FieldKind::Check)],
            &[spec],
        )?
        .id;
    let before = lib.research_snapshot(id)?;
    let field = &before.fields[0];
    let member = &before.rows[0].latest;
    let view = &before.views[0].spec;
    assert_eq!(
        view.condition,
        Some(Condition::Cell(field.id, CellState::Check(false)))
    );
    assert!(before.visible(view).is_empty());
    lib.set_research_cell(
        member,
        field,
        &Default::default(),
        Cell::Value("false".into()),
    )?;
    let checked = lib.research_snapshot(id)?;
    assert_eq!(checked.visible(view), before.rows);
    let previous = lib.research_observation(member, field)?;
    lib.set_research_cell(member, field, &previous, Cell::Empty)?;
    let cleared = lib.research_snapshot(id)?;
    assert!(cleared.visible(view).is_empty());
    assert!(cleared.cells.is_empty());
    assert!(cleared.revisions[&(member.report, field.id)] > previous.revision);
    let mut text = field.spec.clone();
    text.kind = FieldKind::Text;
    assert!(matches!(
        lib.save_research_field(id, Some(field), text),
        Err(ResearchError::InvalidValue)
    ));
    assert_eq!(lib.research_snapshot(id)?, cleared);
    Ok(())
}

#[test]
fn project_snapshot_detects_abstract_and_author_edits() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let (a, project, _) = seed(&path)?;
    let mut b = Library::new(SqliteStore::open(&path)?);
    let before = a.research_snapshot(project)?;
    let paper = b.list()?.remove(0);
    let mut bib = paper.bibliography.clone();
    bib.abstract_text = Some("Replacement text about another topic".into());
    b.edit(&paper, &bib)?;
    let changed = a.research_snapshot(project)?;
    assert_eq!(before.rows, changed.rows);
    assert_ne!(before.content, changed.content);
    let paper = b.list()?.remove(0);
    bib.authors
        .push(Author::Organization("New contributor".into()));
    b.edit(&paper, &bib)?;
    assert_ne!(a.research_snapshot(project)?.content, changed.content);
    Ok(())
}
