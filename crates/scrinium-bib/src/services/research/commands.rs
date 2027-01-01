//! All mutations are complete before refreshing a projection.
use crate::contracts::research::{
    CellEdit, Conflict, Failure, Loaded, Notice, Operation, Outcome, Response,
};
use reference_application::{Library, ResearchError, WorksheetSession};
use reference_domain::{
    ReferenceId,
    research::{ProjectId, ReportId},
};
use reference_storage::{LibraryFile, SqliteStore, StorageError};
use std::path::{Path, PathBuf};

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

/// Kept only across consecutive cell edits in one window. The UI can return
/// this opaque handle but cannot access the connection or alter its contents.
pub(crate) struct CellWriter {
    path: PathBuf,
    file: LibraryFile,
    session: WorksheetSession<SqliteStore>,
}

impl CellWriter {
    fn checked(path: &Path, previous: Option<Box<Self>>) -> Result<Box<Self>, Failure> {
        let file = LibraryFile::capture(path).map_err(|_| Failure::Stale)?;
        if let Some(previous) = previous {
            if previous.path != path || previous.file != file {
                return Err(Failure::Stale);
            }
            return Ok(previous);
        }
        let store = SqliteStore::open_existing(path).map_err(|_| Failure::Storage)?;
        if LibraryFile::capture(path).map_err(|_| Failure::Stale)? != file {
            return Err(Failure::Stale);
        }
        Ok(Box::new(Self {
            path: path.to_owned(),
            file,
            session: WorksheetSession::new(store),
        }))
    }
}

pub(crate) fn execute(
    path: &Path,
    mut active: Option<ProjectId>,
    action: Operation,
    writer: &mut Option<Box<CellWriter>>,
) -> Result<Outcome<Response>, Failure> {
    let previous = writer.take();
    let connection = match action {
        Operation::Cell(edit, value, source) => {
            if Some(edit.event.project) != active {
                return Err(Failure::Stale);
            }
            let mut current = CellWriter::checked(path, previous)?;
            current
                .session
                .save(
                    &edit.event,
                    &edit.field,
                    &edit.previous,
                    value,
                    source.map(|s| *s),
                )
                .map_err(|err| cell_error(current.session.reader(), &edit, err))?;
            return Outcome::refresh(true, || {
                let book = current.session.refresh()?;
                let lib = current.session.reader();
                let loaded = Loaded {
                    book: Some(book),
                    projects: lib.research_projects().map_err(|_| Failure::Storage)?,
                    evidence: lib.research_evidence(&edit.event)?,
                    notice: Some(Notice::Saved),
                    ..Loaded::default()
                };
                *writer = Some(current);
                Ok(Response::Current(Box::new(loaded)))
            });
        }
        Operation::Select | Operation::Open(_) | Operation::History(_) | Operation::Past => {
            SqliteStore::reader(path)
        }
        _ => SqliteStore::open_existing(path),
    };
    let mut lib = Library::new(connection.map_err(|_| Failure::Storage)?);
    let mut result = Loaded::default();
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
        Operation::Cell(..) => return Err(Failure::Invalid),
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
            result.book = Some(std::sync::Arc::new(lib.research_snapshot(p.id)?));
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
