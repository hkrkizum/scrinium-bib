//! The background job owns its connection. No file handle crosses into GPUI.
use super::*;
use reference_application::{Library, ResearchError};
use reference_domain::review::{FullAssessment, Review, SearchSpec};
use reference_storage::StorageError;
use std::path::Path;

pub(super) enum Operation {
    Open(Vec<ReferenceId>),
    Theme(Option<Field>, String, Vec<ResearchEvent>, String),
    Select,
    Create(ProjectSpec, usize, Vec<ReportId>),
    Add(Vec<ReportId>),
    Screen(ResearchEvent, Assessment),
    Full(ResearchEvent, Option<i64>, FullAssessment),
    Log(Box<SearchSpec>, Vec<ReportId>),
    Remove(ResearchEvent),
    History(ReportId),
    Past,
    Field(Option<Field>, FieldSpec),
    Cell(Box<Edit>, Cell),
    SaveView(Option<View>, ViewSpec),
    DeleteView(View),
}

#[derive(Default)]
pub(super) struct Catalog {
    pub projects: Vec<ResearchProject>,
    pub book: Option<Book>,
    pub chosen: Option<Vec<(ReportId, String)>>,
    pub history: Option<Trail>,
    pub reload_failed: bool,
    pub past: Option<Vec<ReportId>>,
    pub message: String,
    pub saved_view: Option<ViewId>,
}

pub(super) type Trail = (Vec<ResearchEvent>, Vec<reference_domain::review::FullEvent>);

pub(super) struct Book {
    pub project: ResearchProject,
    pub rows: Vec<ResearchRow>,
    pub fields: Vec<Field>,
    pub views: Vec<View>,
    pub cells: Cells,
    pub review: Review,
}

pub(super) fn selection(
    trash: bool,
    checked: &[ReferenceId],
    preview: Option<ReferenceId>,
) -> Vec<ReferenceId> {
    if trash {
        Vec::new()
    } else if checked.is_empty() {
        preview.into_iter().collect()
    } else {
        checked.to_vec()
    }
}

pub(super) fn candidates(
    path: &Path,
    ids: &[ReferenceId],
) -> Result<Vec<(ReportId, String)>, String> {
    let mut result = Vec::new();
    for page in ids.chunks(256) {
        for work in SqliteStore::read_selection(path, page).map_err(|_| t("stale"))? {
            let id = ReportId::of(&work.citation_key).ok_or(t("stale"))?;
            result.push((id, work.bibliography.title));
        }
    }
    Ok(result)
}

pub(super) fn explain(err: ResearchError<StorageError>) -> String {
    match err {
        ResearchError::DuplicateName => t("duplicate").into(),
        ResearchError::Conflict | ResearchError::NotFound => t("stale").into(),
        ResearchError::Incompatible(n) => format!("{} {n}", t("incompatible")),
        ResearchError::InvalidValue => t("invalid").into(),
        _ => t("db-error").into(),
    }
}

fn load(lib: &Library<SqliteStore>, project: ResearchProject) -> Result<Book, String> {
    let id = project.id;
    let mut rows: Vec<ResearchRow> = Vec::new();
    let mut cells = Cells::new();
    loop {
        let batch = lib
            .research_rows(id, rows.last().map(|r| r.latest.report), 500)
            .map_err(explain)?;
        let done = batch.len() < 500;
        let reports: Vec<_> = batch.iter().map(|r| r.latest.report).collect();
        if !batch.is_empty() {
            cells.extend(lib.research_cells(id, &reports).map_err(explain)?);
        }
        rows.extend(batch);
        if done {
            break;
        }
    }
    Ok(Book {
        review: lib.review(id).map_err(explain)?,
        project,
        rows,
        cells,
        fields: lib.research_fields(id).map_err(explain)?,
        views: lib.research_views(id).map_err(explain)?,
    })
}

pub(super) fn execute(
    path: &Path,
    mut active: Option<ProjectId>,
    action: Operation,
) -> Result<Catalog, String> {
    let mut lib = Library::new(SqliteStore::open_existing(path).map_err(|_| t("db-error"))?);
    let mut result = Catalog::default();
    let project = || active.ok_or(t("stale"));
    match action {
        Operation::Theme(field, name, members, label) => {
            lib.assign_theme(project()?, field.as_ref(), &name, &members, &label)
                .map_err(explain)?;
            result.message = format!("{}  {}", t("saved"), members.len());
        }
        Operation::Open(ids) => result.chosen = Some(candidates(path, &ids)?),
        Operation::Select => (),
        Operation::Create(spec, starter, ids) => {
            let (fields, views) = STARTERS.get(starter).ok_or(t("invalid"))?.definitions();
            active = Some(
                lib.start_research_project(spec, &ids, &fields, &views)
                    .map_err(explain)?
                    .id,
            );
            result.message = format!("{} {}", t("added"), ids.len());
        }
        Operation::Field(previous, spec) => {
            lib.save_research_field(project()?, previous.as_ref(), spec)
                .map_err(explain)?;
            result.message = t("saved").into();
        }
        Operation::Cell(edit, value) => {
            lib.set_research_cell(&edit.event, &edit.field, &edit.previous, value)
                .map_err(explain)?;
            result.message = t("saved").into();
        }
        Operation::SaveView(previous, spec) => {
            let view = lib
                .save_research_view(project()?, previous.as_ref(), spec)
                .map_err(explain)?;
            result.saved_view = Some(view.id);
            result.message = t("saved").into();
        }
        Operation::DeleteView(view) => {
            lib.delete_research_view(&view).map_err(explain)?;
            result.message = t("deleted").into();
        }
        Operation::Add(ids) => {
            let n = lib.add_reports(project()?, &ids).map_err(explain)?;
            result.message = format!("{} {n}", t("added"));
        }
        Operation::Screen(event, assessment) => {
            lib.screen_report(&event, assessment).map_err(explain)?;
            result.message = t("saved").to_string();
        }
        Operation::Full(first, revision, assessment) => {
            if first.project != project()? {
                return Err(t("stale").into());
            }
            lib.screen_full(&first, revision, &assessment)
                .map_err(explain)?;
            result.message = t("saved").into();
        }
        Operation::Log(spec, ids) => {
            lib.record_batch(project()?, &spec, &ids).map_err(explain)?;
            result.message = format!("{} {}", t("log-saved"), ids.len());
        }
        Operation::Remove(event) => {
            lib.remove_report(&event).map_err(explain)?;
            result.message = t("removed-info").into();
        }
        Operation::History(id) => {
            let first = lib.research_history(project()?, id).map_err(explain)?;
            let second = lib
                .review(project()?)
                .map_err(explain)?
                .history
                .into_iter()
                .filter(|e| e.report == id)
                .collect();
            result.history = Some((first, second));
            return Ok(result);
        }
        Operation::Past => {
            result.past = Some(lib.past_reports(project()?).map_err(explain)?);
            return Ok(result);
        }
    }
    // Do not offer a second submission when only reloading the committed
    // write failed. A search log is intentionally not idempotent.
    if let Err(reason) = reload(&lib, active, &mut result) {
        if result.message.is_empty() {
            return Err(reason);
        }
        result.reload_failed = true;
    }
    Ok(result)
}

fn reload(
    lib: &Library<SqliteStore>,
    active: Option<ProjectId>,
    result: &mut Catalog,
) -> Result<(), String> {
    result.projects = lib.research_projects().map_err(|_| t("db-error"))?;
    if let Some(p) = result
        .projects
        .iter()
        .find(|p| Some(p.id) == active)
        .or_else(|| result.projects.first())
    {
        result.book = Some(load(lib, p.clone())?);
    }
    Ok(())
}
