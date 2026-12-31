//! Persistence boundary for review history and second-pass screening.
use crate::{
    library::Library,
    research::{ResearchError, ResearchStore},
};
use reference_domain::{
    research::{ProjectId, ReportId, ResearchEvent},
    review::{Batch, FullAssessment, FullEvent, Review, SearchSpec},
};

/// All writes verify project and active membership inside the transaction.
pub trait ReviewStore: ResearchStore {
    /// Load a project's searches and eligibility decisions from one snapshot.
    fn review(&self, project: ProjectId) -> Result<Review, ResearchError<Self::Error>>;

    /// Persist every occurrence, marking repeats without deleting reports.
    fn record_batch(
        &mut self,
        project: ProjectId,
        spec: &SearchSpec,
        reports: &[ReportId],
    ) -> Result<Batch, ResearchError<Self::Error>>;

    /// Save only against the current primary decision and last observed full judgment.
    fn screen_full(
        &mut self,
        first: &ResearchEvent,
        expected: Option<i64>,
        value: &FullAssessment,
    ) -> Result<FullEvent, ResearchError<Self::Error>>;
}

impl<S: ReviewStore> Library<S> {
    /// Read the evidence trail, including inactive and superseded decisions.
    pub fn review(&self, project: ProjectId) -> Result<Review, ResearchError<S::Error>> {
        self.0.review(project)
    }

    /// Log a search or import without changing membership or judgments.
    pub fn record_batch(
        &mut self,
        project: ProjectId,
        spec: &SearchSpec,
        reports: &[ReportId],
    ) -> Result<Batch, ResearchError<S::Error>> {
        self.0.record_batch(project, spec, reports)
    }

    /// Assess an accepted report, preserving both rounds' previous judgments.
    pub fn screen_full(
        &mut self,
        first: &ResearchEvent,
        expected: Option<i64>,
        value: &FullAssessment,
    ) -> Result<FullEvent, ResearchError<S::Error>> {
        self.0.screen_full(first, expected, value)
    }
}
