//! All mutations are complete before refreshing a projection.
use crate::contracts::research::{
    CellEdit, Conflict, Failure, Loaded, Notice, Operation, Outcome, Response,
};
use reference_application::{Library, ResearchError};
use reference_domain::{
    ReferenceId,
    research::{ProjectId, ReportId},
};
use reference_storage::{SqliteStore, StorageError};
use std::path::Path;

pub(crate) fn candidates(
    path: &Path,
    ids: &[ReferenceId],
) -> Result<Vec<(ReportId, String)>, Failure> {
    let mut result = Vec::new();
    for page in ids.chunks(256) {
        for work in super::records(path, page)? {
            let id = ReportId::of(&work.citation_key).ok_or(Failure::Stale)?;
            result.push((id, work.bibliography.title));
        }
    }
    Ok(result)
}

pub(crate) fn execute(
    path: &Path,
    mut active: Option<ProjectId>,
    action: Operation,
) -> Result<Outcome<Response>, Failure> {
    let connection = match &action {
        Operation::Select | Operation::Open(_) | Operation::History(_) | Operation::Past => {
            SqliteStore::reader(path)
        }
        _ => SqliteStore::open_existing(path),
    };
    let mut lib = Library::new(connection.map_err(|_| Failure::Storage)?);
    let mut result = Loaded::default();
    let mut reload_sources = None;
    let project = || active.ok_or(Failure::Stale);
    match &action {
        Operation::Screen(event, _) | Operation::Remove(event) if Some(event.project) != active => {
            return Err(Failure::Stale);
        }
        Operation::DeleteView(view) if Some(view.project) != active => return Err(Failure::Stale),
        _ => (),
    }
    match action {
        Operation::Theme(proposal) => {
            let edit = reference_application::ThemeEdit {
                field: proposal.field.as_ref(),
                name: &proposal.name,
                members: &proposal.members,
                label: &proposal.label,
                revisions: &proposal.source.revisions,
            };
            proposal.model.verify(path)?;
            lib.confirm_theme(project()?, &edit, &proposal.source)?;
            result.notice = Some(Notice::Assigned(edit.members.len()));
        }
        Operation::Open(ids) => result.chosen = Some(candidates(path, &ids)?),
        Operation::Select => (),
        Operation::Create(spec, (fields, views), ids) => {
            active = Some(lib.start_research_project(spec, &ids, &fields, &views)?.id);
            result.notice = Some(Notice::Added(ids.len()));
        }
        Operation::Field(previous, spec) => {
            lib.save_research_field(project()?, previous.as_ref(), spec)?;
            result.notice = Some(Notice::Saved);
        }
        Operation::Cell(edit, value, source) => {
            if edit.event.project != project()? {
                return Err(Failure::Stale);
            }
            if let Some(source) = source {
                lib.save_research_evidence(&edit.event, &edit.field, &edit.previous, value, *source)
            } else {
                lib.set_research_cell(&edit.event, &edit.field, &edit.previous, value)
            }
            .map_err(|err| cell_error(&lib, &edit, err))?;
            reload_sources = Some(edit.event);
            result.notice = Some(Notice::Saved);
        }
        Operation::SaveView(previous, spec) => {
            let view = lib.save_research_view(project()?, previous.as_ref(), spec)?;
            result.saved_view = Some(view.id);
            result.notice = Some(Notice::Saved);
        }
        Operation::DeleteView(view) => {
            lib.delete_research_view(&view)?;
            result.notice = Some(Notice::Deleted);
        }
        Operation::Add(ids) => {
            let n = lib.add_reports(project()?, &ids)?;
            result.notice = Some(Notice::Added(n));
        }
        Operation::Screen(event, assessment) => {
            lib.screen_report(&event, assessment)?;
            result.notice = Some(Notice::Saved);
        }
        Operation::Full(first, revision, assessment) => {
            if first.project != project()? {
                return Err(Failure::Stale);
            }
            lib.screen_full(&first, revision, &assessment)?;
            result.notice = Some(Notice::Saved);
        }
        Operation::Log(spec, ids) => {
            lib.record_batch(project()?, &spec, &ids)?;
            result.notice = Some(Notice::Logged(ids.len()));
        }
        Operation::Remove(event) => {
            lib.remove_report(&event)?;
            result.notice = Some(Notice::Removed);
        }
        Operation::History(id) => {
            let first = lib.research_history(project()?, id)?;
            let second = lib
                .review(project()?)?
                .history
                .into_iter()
                .filter(|e| e.report == id)
                .collect();
            return Ok(Outcome::Read(Response::History((first, second))));
        }
        Operation::Past => {
            return Ok(Outcome::Read(Response::Past(lib.past_reports(project()?)?)));
        }
    }
    Outcome::refresh(result.notice.is_some(), || {
        result.projects = lib.research_projects().map_err(|_| Failure::Storage)?;
        let selected = match active {
            Some(id) => Some(
                result
                    .projects
                    .iter()
                    .find(|p| p.id == id)
                    .ok_or(Failure::Stale)?,
            ),
            None => result.projects.first(),
        };
        if let Some(p) = selected {
            result.book = Some(lib.research_snapshot(p.id)?);
        }
        if let Some(member) = reload_sources {
            result.evidence = lib.research_evidence(&member)?;
        }
        Ok(Response::Current(Box::new(result)))
    })
}

fn cell_error(
    lib: &Library<SqliteStore>,
    edit: &CellEdit,
    err: ResearchError<StorageError>,
) -> Failure {
    if matches!(err, ResearchError::Conflict)
        && let Ok(current) = lib.research_observation(&edit.event, &edit.field)
        && current != edit.previous
    {
        let sources = lib
            .research_evidence(&edit.event)
            .unwrap_or_default()
            .into_iter()
            .rev()
            .filter(|link| link.field == edit.field.id)
            .take(3)
            .map(|link| (link.name, link.source.page))
            .collect();
        return Failure::CellConflict(Box::new(Conflict {
            before: edit.previous.clone(),
            current,
            sources,
        }));
    }
    err.into()
}
