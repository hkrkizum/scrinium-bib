//! Read-only access to one project's active reports and review history.
use crate::{library::Library, research::ResearchError};
use reference_domain::{
    project::{ContentStamps, ProjectRevision, ProjectScope, ResearchSnapshot},
    research::{ProjectId, ReportId, ResearchRow},
};

/// The reader must obtain all components at the same point in time and release
/// its read transaction before returning to a possibly long-running caller.
pub trait ResearchSnapshotReader {
    /// Failure reading the backing store.
    type Error: std::error::Error + 'static;

    /// Read exactly the named project. An unknown project is not an empty one.
    fn snapshot(&self, project: ProjectId) -> Result<ResearchSnapshot, ResearchError<Self::Error>>;

    /// Check dependencies only. Observations and layouts affect visible scopes.
    fn current(
        &self,
        project: ProjectId,
        content: &ContentStamps,
        visible: Option<&ProjectRevision>,
    ) -> Result<bool, ResearchError<Self::Error>> {
        let snapshot = self.snapshot(project)?;
        Ok(snapshot.project.id == project
            && snapshot.content == *content
            && visible.is_none_or(|v| snapshot.revision() == *v))
    }
}

impl<S: ResearchSnapshotReader> Library<S> {
    /// Load the complete immutable project without granting registration rights.
    pub fn research_snapshot(
        &self,
        project: ProjectId,
    ) -> Result<ResearchSnapshot, ResearchError<S::Error>> {
        let snapshot = self.0.snapshot(project)?;
        if snapshot.project.id != project {
            return Err(ResearchError::NotFound);
        }
        Ok(snapshot)
    }

    /// Recheck the named project and its decisions on every scoped read.
    /// An empty allowed set cannot be interpreted as an unrestricted query.
    pub fn research_selection(
        &self,
        project: ProjectId,
        scope: ProjectScope<'_>,
        allowed: Option<&[ReportId]>,
    ) -> Result<Vec<ResearchRow>, ResearchError<S::Error>> {
        Ok(self.research_snapshot(project)?.select(scope, allowed))
    }
}
