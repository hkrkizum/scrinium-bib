//! Project view state and localization of typed service outcomes.
use super::*;
pub(super) use crate::contracts::research::{CellEdit, Operation, Trail};
use crate::contracts::research::{Failure, Notice, Outcome, Response};
use crate::services::research;
use reference_domain::{
    project::ResearchSnapshot,
    worksheet::{Observation, SavedEvidence},
};
use std::path::Path;

#[derive(Default)]
pub(super) struct Catalog {
    pub writer: Option<Box<research::CellWriter>>,
    pub projects: Vec<ResearchProject>,
    pub book: Option<Book>,
    pub chosen: Option<Vec<(ReportId, String)>>,
    pub history: Option<Trail>,
    pub reload_failed: bool,
    pub past: Option<Vec<ReportId>>,
    pub message: String,
    pub saved_view: Option<ViewId>,
    pub evidence: Vec<SavedEvidence>,
}

pub(super) struct Book(std::sync::Arc<ResearchSnapshot>);

impl std::ops::Deref for Book {
    type Target = ResearchSnapshot;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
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

#[cfg(test)]
pub(super) use crate::services::research::candidates;

pub(super) fn explain(err: Failure) -> String {
    match err {
        Failure::Duplicate => t("duplicate").into(),
        Failure::Stale => t("stale").into(),
        Failure::Incompatible(n) => format!("{} {n}", t("incompatible")),
        Failure::Invalid => t("invalid").into(),
        Failure::Storage => t("db-error").into(),
        Failure::CellConflict(change) => {
            let display = |obs: &Observation| {
                let value = match &obs.value {
                    Cell::Empty => t("empty"),
                    Cell::Missing => t("missing"),
                    Cell::NotApplicable => t("na"),
                    Cell::Value(raw) => raw,
                };
                format!("{value} (v{})", obs.revision)
            };
            let mut message = format!(
                "{}  {} -> {}",
                t("cell-conflict"),
                display(&change.before),
                display(&change.current)
            );
            for (name, page) in change.sources {
                message.push_str(&format!("  {name} p.{page}"));
            }
            message
        }
    }
}

pub(super) fn execute(
    path: &Path,
    active: Option<ProjectId>,
    action: Operation,
) -> Result<Catalog, String> {
    execute_with_writer(path, active, action, None)
}

pub(super) fn execute_with_writer(
    path: &Path,
    active: Option<ProjectId>,
    action: Operation,
    writer: Option<Box<research::CellWriter>>,
) -> Result<Catalog, String> {
    let mut catalog = Catalog {
        writer,
        ..Catalog::default()
    };
    match research::execute(path, active, action, &mut catalog.writer).map_err(explain)? {
        Outcome::RefreshRequired => catalog.reload_failed = true,
        Outcome::Read(reply) | Outcome::Saved(reply) => match reply {
            Response::Past(ids) => catalog.past = Some(ids),
            Response::History(trail) => catalog.history = Some(trail),
            Response::Current(snapshot) => {
                catalog.projects = snapshot.projects;
                catalog.book = snapshot.book.map(Book);
                catalog.chosen = snapshot.chosen;
                catalog.evidence = snapshot.evidence;
                catalog.saved_view = snapshot.saved_view;
                catalog.message = match snapshot.notice {
                    None => String::new(),
                    Some(Notice::Saved) => t("saved").into(),
                    Some(Notice::Assigned(n)) => format!("{}  {n}", t("saved")),
                    Some(Notice::Added(n)) => format!("{} {n}", t("added")),
                    Some(Notice::Removed) => t("removed-info").into(),
                    Some(Notice::Deleted) => t("deleted").into(),
                    Some(Notice::Logged(n)) => format!("{} {n}", t("log-saved")),
                }
            }
        },
    }
    Ok(catalog)
}
