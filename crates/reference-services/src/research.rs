//! Research workflows built from independent project, worksheet and read capabilities.
use crate::contracts::research::{
    Appraisals, Assess, CellEdit, Conflict, Failure, Loaded, ModelSelection, Notice, Operation,
    Outcome, Response,
};
use reference_application::{
    AppraisalStore, Library, ResearchError, ResearchSnapshotReader, ResearchStore, ReviewStore,
    WorksheetSession, WorksheetStore,
};
use reference_domain::{
    Reference, ReferenceId,
    research::{ProjectId, ReportId, ResearchEvent},
    worksheet::{Cell, Evidence},
};

/// Resolve identities without retaining a second copy of an entire library.
pub fn candidates(
    ids: &[ReferenceId],
    mut read: impl FnMut(&[ReferenceId]) -> Result<Vec<Reference>, Failure>,
) -> Result<Vec<(ReportId, String)>, Failure> {
    let mut result = Vec::new();
    for page in ids.chunks(256) {
        for work in read(page)? {
            let id = ReportId::of(&work.citation_key).ok_or(Failure::Stale)?;
            result.push((id, work.bibliography.title));
        }
    }
    Ok(result)
}

/// Execute an appraisal and refresh evidence without losing a successful commit.
pub fn assess<S: AppraisalStore + WorksheetStore>(
    db: &mut S,
    member: &ResearchEvent,
    action: Assess,
) -> Result<Outcome<Appraisals>, Failure> {
    let saved = !matches!(action, Assess::Read);
    match action {
        Assess::Read => (),
        Assess::Save(data) => {
            let (old, value, source) = *data;
            db.save_appraisal(member, old.as_ref(), &value, source.as_ref())?;
        }
        Assess::Delete(old) => db.delete_appraisal(member, &old)?,
    }
    Outcome::refresh(saved, || {
        Ok(Appraisals {
            entries: db.appraisals(member)?,
            evidence: db.evidence(member)?,
        })
    })
}

/// Apply a project command using an existing connection, a model generation
/// verifier and a bounded reader for candidate reports. Cell edits require a session.
pub fn execute<S, E>(
    lib: &mut Library<S>,
    mut active: Option<ProjectId>,
    action: Operation,
    verify: impl FnOnce(&ModelSelection) -> Result<(), Failure>,
    read: impl FnMut(&[ReferenceId]) -> Result<Vec<Reference>, Failure>,
) -> Result<Outcome<Response>, Failure>
where
    S: ResearchStore<Error = E> + ResearchSnapshotReader<Error = E> + WorksheetStore + ReviewStore,
    E: std::error::Error + 'static,
{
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
            verify(&proposal.model)?;
            lib.confirm_theme(project()?, &edit, &proposal.source)?;
            result.notice = Some(Notice::Assigned(edit.members.len()));
        }
        Operation::Open(ids) => result.chosen = Some(candidates(&ids, read)?),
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

/// Reuse the current editing session only while it describes the same project.
pub fn save_cell<S, E>(
    session: &mut WorksheetSession<S>,
    active: Option<ProjectId>,
    edit: &CellEdit,
    value: Cell,
    source: Option<Evidence>,
) -> Result<Outcome<Response>, Failure>
where
    S: WorksheetStore + ResearchStore<Error = E> + ResearchSnapshotReader<Error = E>,
    E: std::error::Error + 'static,
{
    if Some(edit.event.project) != active {
        return Err(Failure::Stale);
    }
    session
        .save(&edit.event, &edit.field, &edit.previous, value, source)
        .map_err(|err| cell_error(session.reader(), edit, err))?;
    Outcome::refresh(true, || {
        let book = session.refresh()?;
        let lib = session.reader();
        let loaded = Loaded {
            book: Some(book),
            projects: lib.research_projects().map_err(|_| Failure::Storage)?,
            evidence: lib.research_evidence(&edit.event)?,
            notice: Some(Notice::Saved),
            ..Loaded::default()
        };
        Ok(Response::Current(Box::new(loaded)))
    })
}

fn cell_error<S: WorksheetStore>(
    lib: &Library<S>,
    edit: &CellEdit,
    err: ResearchError<S::Error>,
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
