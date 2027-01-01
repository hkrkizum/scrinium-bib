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

    /// Connection-local generation for commits by other writers. Return None
    /// to always refresh in full. Never compare values across connections.
    fn external_generation(&self) -> Result<Option<i64>, ResearchError<Self::Error>> {
        Ok(None)
    }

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

use crate::{research::ResearchStore, worksheet::WorksheetStore};
use reference_domain::{
    research::ResearchEvent,
    worksheet::{Cell, Evidence, Field, Observation},
};
use std::sync::Arc;

/// A single writer restricted to cell operations. No read transaction is held
/// while the user edits. Any other commit invalidates the cached projection.
pub struct WorksheetSession<S> {
    lib: Library<S>,
    cached: Option<(i64, Arc<ResearchSnapshot>)>,
    pending: Option<(ResearchEvent, Field)>,
}

impl<S, E> WorksheetSession<S>
where
    S: WorksheetStore + ResearchStore<Error = E> + ResearchSnapshotReader<Error = E>,
    E: std::error::Error + 'static,
{
    /// Start a new editing session. The first save loads all project data.
    pub fn new(store: S) -> Self {
        Self {
            lib: Library::new(store),
            cached: None,
            pending: None,
        }
    }

    /// Borrow for reads, including conflict and evidence reporting.
    pub fn reader(&self) -> &Library<S> {
        &self.lib
    }

    /// Confirm a value or a quotation with the same optimistic check as an
    /// independent edit. Never replay a save if the following refresh fails.
    pub fn save(
        &mut self,
        member: &ResearchEvent,
        field: &Field,
        previous: &Observation,
        value: Cell,
        source: Option<Evidence>,
    ) -> Result<(), ResearchError<E>> {
        if self.pending.take().is_some() {
            self.cached = None;
        }
        if let Some(source) = source {
            self.lib
                .save_research_evidence(member, field, previous, value, source)?;
        } else {
            self.lib.set_research_cell(member, field, previous, value)?;
        }
        self.pending = Some((member.clone(), field.clone()));
        Ok(())
    }

    /// Use the stored revision even on a clear or an evidence-only update.
    /// Recheck after reading the row so a concurrent commit cannot mix epochs.
    pub fn refresh(&mut self) -> Result<Arc<ResearchSnapshot>, ResearchError<E>> {
        let (member, field) = self.pending.take().ok_or(ResearchError::Conflict)?;
        let cache = self.cached.take();
        if let Some((generation, mut book)) = cache
            && book.project.id == member.project
        {
            let next = self.lib.research_observation(&member, &field)?;
            if self.lib.0.external_generation()? == Some(generation)
                && Arc::make_mut(&mut book).refresh_observation(&member, &field, next)
            {
                self.cached = Some((generation, book.clone()));
                return Ok(book);
            }
        }
        // Capture the baseline before reading, never after. A concurrent
        // commit can then only cause an extra reload on the following edit.
        let generation = self.lib.0.external_generation()?;
        let book = Arc::new(self.lib.research_snapshot(member.project)?);
        self.cached = generation.map(|n| (n, book.clone()));
        Ok(book)
    }
}
