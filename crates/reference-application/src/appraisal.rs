//! Persistence boundary for a report's repeatable review entries.

use crate::research::ResearchError;
use reference_domain::{
    appraisal::{Appraisal, Entry},
    research::ResearchEvent,
    worksheet::SavedEvidence,
};

/// Each write checks the active member and, for changes, the previous revision.
pub trait AppraisalStore {
    /// Failure reported by the persistence implementation.
    type Error: std::error::Error + 'static;

    /// Load the entries owned by the observed member. Verify their PDF links.
    fn appraisals(&self, member: &ResearchEvent) -> Result<Vec<Entry>, ResearchError<Self::Error>>;

    /// Add a new entry or replace a previous revision. New evidence must have
    /// been confirmed in this report and project.
    fn save_appraisal(
        &mut self,
        member: &ResearchEvent,
        previous: Option<&Entry>,
        value: &Appraisal,
        source: Option<&SavedEvidence>,
    ) -> Result<(), ResearchError<Self::Error>>;

    /// Delete just this entry, leaving its report, worksheet and PDF intact.
    fn delete_appraisal(
        &mut self,
        member: &ResearchEvent,
        previous: &Entry,
    ) -> Result<(), ResearchError<Self::Error>>;
}
