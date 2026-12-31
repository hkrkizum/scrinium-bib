//! Local research operations. No destination file, publication, or clipboard side effects.
use reference_domain::research::{
    Assessment, ProjectId, ProjectSpec, ReportId, ResearchEvent, ResearchProject, ResearchRow,
};
use thiserror::Error;

use crate::library::Library;

/// Failures a research client can display without parsing database errors.
#[derive(Debug, Error)]
pub enum ResearchError<E> {
    /// A project already has this name in the open library.
    #[error("research project name already used")]
    DuplicateName,
    /// The selected project or an active report cannot be resolved here.
    #[error("research project or report unavailable")]
    NotFound,
    /// The record changed or was detached after the client read it.
    #[error("research membership changed; reload before editing")]
    Conflict,
    /// The requested page size is out of bounds.
    #[error("invalid research page size")]
    InvalidLimit,
    /// A definition, reference or cell value is invalid for this project.
    #[error("invalid research field, value or layout")]
    InvalidValue,
    /// A proposed definition cannot represent all observations.
    #[error("{0} observations cannot be converted")]
    Incompatible(usize),
    /// Underlying storage failure. The operation was not committed.
    #[error("could not access research records")]
    Storage(#[source] E),
}

/// Persistence boundary for research operations within one library.
pub trait ResearchStore {
    /// Failure reported by this project store.
    type Error: std::error::Error + 'static;

    /// Insert a validated project and return its persistent identity.
    fn create_project(
        &mut self,
        spec: ProjectSpec,
    ) -> Result<ResearchProject, ResearchError<Self::Error>>;

    /// Enumerate projects by name.
    fn projects(&self) -> Result<Vec<ResearchProject>, Self::Error>;

    /// Attach existing active works in a single transaction, skipping existing links.
    fn enroll(
        &mut self,
        project: ProjectId,
        reports: &[ReportId],
    ) -> Result<usize, ResearchError<Self::Error>>;

    /// Read active members in stable report identity order. Reject limits outside
    /// 1..=500 with InvalidLimit before loading rows.
    fn members(
        &self,
        project: ProjectId,
        after: Option<ReportId>,
        limit: u32,
    ) -> Result<Vec<ResearchRow>, ResearchError<Self::Error>>;

    /// Append only if the active membership still matches the observed event.
    /// An absent assessment means removal, never exclusion.
    fn revise(
        &mut self,
        previous: &ResearchEvent,
        assessment: Option<&Assessment>,
    ) -> Result<ResearchEvent, ResearchError<Self::Error>>;

    /// List previously enrolled tokens currently absent from the active list.
    fn past_members(&self, project: ProjectId)
    -> Result<Vec<ReportId>, ResearchError<Self::Error>>;

    /// Read one pair's history in event order, including prior memberships.
    fn history(
        &self,
        project: ProjectId,
        report: ReportId,
    ) -> Result<Vec<ResearchEvent>, ResearchError<Self::Error>>;
}

impl<S: ResearchStore> Library<S> {
    /// Create an empty research project without registering a writing destination.
    pub fn create_research_project(
        &mut self,
        spec: ProjectSpec,
    ) -> Result<ResearchProject, ResearchError<S::Error>> {
        self.0.create_project(spec)
    }

    /// List project names and objectives, including empty projects.
    pub fn research_projects(&self) -> Result<Vec<ResearchProject>, S::Error> {
        self.0.projects()
    }

    /// Add a selection without copying bibliographies. Return the number newly joined.
    pub fn add_reports(
        &mut self,
        project: ProjectId,
        reports: &[ReportId],
    ) -> Result<usize, ResearchError<S::Error>> {
        self.0.enroll(project, reports)
    }

    /// Load 1 to 500 active rows. Pass the last report ID for the next page.
    pub fn research_rows(
        &self,
        project: ProjectId,
        after: Option<ReportId>,
        limit: u32,
    ) -> Result<Vec<ResearchRow>, ResearchError<S::Error>> {
        self.0.members(project, after, limit)
    }

    /// Record a title/abstract decision against the exact version shown to the reviewer.
    pub fn screen_report(
        &mut self,
        previous: &ResearchEvent,
        assessment: Assessment,
    ) -> Result<ResearchEvent, ResearchError<S::Error>> {
        self.0.revise(previous, Some(&assessment))
    }

    /// Leave a project without discarding prior assessments or shared data.
    pub fn remove_report(
        &mut self,
        previous: &ResearchEvent,
    ) -> Result<ResearchEvent, ResearchError<S::Error>> {
        self.0.revise(previous, None)
    }

    /// List detached, trashed and purged reports so the review trail remains discoverable.
    pub fn past_reports(
        &self,
        project: ProjectId,
    ) -> Result<Vec<ReportId>, ResearchError<S::Error>> {
        self.0.past_members(project)
    }

    /// Inspect the project-local review trail, even after removal.
    pub fn research_history(
        &self,
        project: ProjectId,
        report: ReportId,
    ) -> Result<Vec<ResearchEvent>, ResearchError<S::Error>> {
        self.0.history(project, report)
    }
}
