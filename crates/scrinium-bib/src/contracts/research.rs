//! Research commands contain stable inputs, never widget or database handles.
use reference_domain::{
    appraisal::{Appraisal, Entry},
    worksheet::SavedEvidence,
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Duplicate,
    Stale,
    CellConflict(Box<Conflict>),
    Incompatible(usize),
    Invalid,
    Storage,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(fmt, "{self:?}")
    }
}
impl std::error::Error for Failure {}

impl<E> From<reference_application::ResearchError<E>> for Failure {
    fn from(error: reference_application::ResearchError<E>) -> Self {
        use reference_application::ResearchError as E;
        match error {
            E::DuplicateName => Self::Duplicate,
            E::NotFound | E::Conflict => Self::Stale,
            E::Incompatible(n) => Self::Incompatible(n),
            E::InvalidValue | E::InvalidLimit => Self::Invalid,
            E::Storage(_) => Self::Storage,
        }
    }
}

pub(crate) enum Assess {
    Read,
    Save(Box<(Option<Entry>, Appraisal, Option<SavedEvidence>)>),
    Delete(Box<Entry>),
}

pub(crate) struct Appraisals {
    pub entries: Vec<Entry>,
    pub evidence: Vec<SavedEvidence>,
}

pub(crate) enum Outcome<T> {
    Read(T),
    Saved(T),
    RefreshRequired,
}

impl<T> Outcome<T> {
    pub(crate) fn refresh(
        saved: bool,
        reload: impl FnOnce() -> Result<T, Failure>,
    ) -> Result<Self, Failure> {
        match (saved, reload()) {
            (true, Ok(data)) => Ok(Self::Saved(data)),
            (true, Err(_)) => Ok(Self::RefreshRequired),
            (false, result) => result.map(Self::Read),
        }
    }
}

use reference_domain::{
    ReferenceId,
    project::ResearchSnapshot,
    research::{Assessment, ProjectSpec, ReportId, ResearchEvent, ResearchProject},
    review::{FullAssessment, SearchSpec},
    worksheet::{Cell, Evidence, Field, FieldSpec, Observation, Revisions, View, ViewId, ViewSpec},
};

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Conflict {
    pub before: Observation,
    pub current: Observation,
    pub sources: Vec<(String, usize)>,
}

pub(crate) struct CellEdit {
    pub event: ResearchEvent,
    pub field: Field,
    pub previous: Observation,
}

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum ModelSelection {
    Lexical,
    Automatic(Option<String>),
}

pub(crate) struct Proposal {
    pub field: Option<Field>,
    pub name: String,
    pub members: Vec<ResearchEvent>,
    pub label: String,
    pub revisions: Revisions,
    pub content: reference_domain::project::ContentStamps,
    pub model: ModelSelection,
}

pub(crate) enum Operation {
    Open(Vec<ReferenceId>),
    Theme(Box<Proposal>),
    Select,
    Create(ProjectSpec, (Vec<FieldSpec>, Vec<ViewSpec>), Vec<ReportId>),
    Add(Vec<ReportId>),
    Screen(ResearchEvent, Assessment),
    Full(ResearchEvent, Option<i64>, FullAssessment),
    Log(Box<SearchSpec>, Vec<ReportId>),
    Remove(ResearchEvent),
    History(ReportId),
    Past,
    Field(Option<Field>, FieldSpec),
    Cell(Box<CellEdit>, Cell, Option<Box<Evidence>>),
    SaveView(Option<View>, ViewSpec),
    DeleteView(View),
}

pub(crate) type Trail = (Vec<ResearchEvent>, Vec<reference_domain::review::FullEvent>);

pub(crate) enum Notice {
    Saved,
    Assigned(usize),
    Added(usize),
    Removed,
    Deleted,
    Logged(usize),
}

#[derive(Default)]
pub(crate) struct Loaded {
    pub projects: Vec<ResearchProject>,
    pub book: Option<ResearchSnapshot>,
    pub chosen: Option<Vec<(ReportId, String)>>,
    pub notice: Option<Notice>,
    pub saved_view: Option<ViewId>,
    pub evidence: Vec<SavedEvidence>,
}

pub(crate) enum Response {
    Current(Box<Loaded>),
    History(Trail),
    Past(Vec<ReportId>),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_refresh_after_a_write_cannot_be_retried_as_a_rejected_write() {
        let fail = || Err::<(), _>(Failure::Storage);
        assert!(matches!(
            Outcome::refresh(true, fail),
            Ok(Outcome::RefreshRequired)
        ));
        assert!(matches!(
            Outcome::refresh(false, fail),
            Err(Failure::Storage)
        ));
        assert!(matches!(
            Outcome::refresh(true, || Ok(1)),
            Ok(Outcome::Saved(1))
        ));
    }
}
