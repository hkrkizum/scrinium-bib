//! Research use cases own their connections. The UI only receives owned results.
pub(crate) mod catalog;
mod commands;
#[cfg(test)]
pub(crate) use self::commands::candidates;
pub(crate) use self::commands::{CellWriter, execute};
pub(crate) mod finding;
pub(crate) mod notes;
pub(crate) mod pages;
#[cfg(any(debug_assertions, test))]
pub(crate) mod samples;

use crate::contracts::research::{Appraisals, Assess, Failure, Outcome};
use reference_application::{AppraisalStore, WorksheetStore};
use reference_domain::{Reference, ReferenceId, research::ResearchEvent};
use reference_storage::SqliteStore;
use std::path::Path;

pub(crate) fn records(path: &Path, ids: &[ReferenceId]) -> Result<Vec<Reference>, Failure> {
    SqliteStore::read_selection(path, ids).map_err(|_| Failure::Stale)
}

#[cfg(test)]
pub(crate) fn test_records(path: &Path) -> Result<Vec<Reference>, Box<dyn std::error::Error>> {
    use reference_application::ReferenceStore;
    Ok(SqliteStore::open_existing(path)?.list()?)
}

pub(crate) fn assess(
    path: &Path,
    member: &ResearchEvent,
    action: Assess,
) -> Result<Outcome<Appraisals>, Failure> {
    let saved = !matches!(action, Assess::Read);
    let mut db = if saved {
        SqliteStore::open_existing(path)
    } else {
        SqliteStore::reader(path)
    }
    .map_err(|_| Failure::Storage)?;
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

use crate::contracts::research::ModelSelection;
impl ModelSelection {
    pub(crate) fn capture(path: &Path, lexical: bool) -> Result<Self, Failure> {
        if lexical {
            Ok(Self::Lexical)
        } else {
            crate::services::semantic::generation(path)
                .map(Self::Automatic)
                .map_err(|_| Failure::Storage)
        }
    }

    pub(crate) fn verify(&self, path: &Path) -> Result<(), Failure> {
        if *self == Self::capture(path, matches!(self, Self::Lexical))? {
            Ok(())
        } else {
            Err(Failure::Stale)
        }
    }
}

use reference_domain::{
    project::{ContentStamps, ProjectRevision, ResearchSnapshot},
    research::ProjectId,
};

pub(crate) fn snapshot(path: &Path, project: ProjectId) -> Result<ResearchSnapshot, Failure> {
    let db = SqliteStore::reader(path).map_err(|_| Failure::Storage)?;
    Ok(reference_application::Library::new(db).research_snapshot(project)?)
}

/// Capture inputs without retaining a second copy of abstracts or cell text.
#[derive(PartialEq, Eq)]
pub(crate) enum ScopeStamp {
    Reports(ProjectId, ContentStamps),
    Visible(ProjectRevision),
}

impl ScopeStamp {
    pub(crate) fn capture(book: &ResearchSnapshot, visible: bool) -> Self {
        if visible {
            Self::Visible(book.revision())
        } else {
            Self::Reports(book.project.id, book.content.clone())
        }
    }
    pub(crate) fn verify(&self, path: &Path) -> Result<(), Failure> {
        use reference_application::ResearchSnapshotReader;
        let (project, expected, visible) = match self {
            Self::Reports(id, content) => (*id, content, None),
            Self::Visible(rev) => (rev.project, &rev.content, Some(rev)),
        };
        let reader = SqliteStore::reader(path).map_err(|_| Failure::Storage)?;
        if reader.current(project, expected, visible)? {
            Ok(())
        } else {
            Err(Failure::Stale)
        }
    }
}

/// Validate the inputs on both sides of the slow operation. Never hold
/// a read transaction while the caller searches or renders a PDF.
pub(crate) fn scoped<T, E>(
    path: &Path,
    scope: Option<&ScopeStamp>,
    map: impl Fn(Failure) -> E,
    run: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let _priority = crate::services::semantic::jobs::foreground();
    if let Some(stamp) = scope {
        stamp.verify(path).map_err(&map)?;
    }
    let result = run()?;
    if let Some(stamp) = scope {
        stamp.verify(path).map_err(map)?;
    }
    Ok(result)
}

use crate::services::semantic::atlas::{self, Job, Output};

pub(crate) fn analyze(
    path: &Path,
    ids: &[ReferenceId],
    job: Job,
    lexical: bool,
    scope: &ScopeStamp,
) -> Result<(Output, ModelSelection), Failure> {
    scoped(
        path,
        Some(scope),
        |e| e,
        || {
            // Graphs are derived from explicit links and citations alone.
            let lexical = lexical || matches!(&job, Job::Graph(_));
            let model = ModelSelection::capture(path, lexical)?;
            let result = atlas::compute(path, ids, job, lexical).map_err(|_| Failure::Storage)?;
            model.verify(path)?;
            Ok((result, model))
        },
    )
}

pub(crate) fn replacement_pages(
    path: &Path,
    edit: &crate::contracts::research::CellEdit,
) -> Result<Vec<(String, u32)>, Failure> {
    let db = SqliteStore::reader(path).map_err(|_| Failure::Storage)?;
    Ok(db.evidence_pages(&edit.event, &edit.field)?)
}

pub(crate) fn reference_targets(
    path: &Path,
    member: &ResearchEvent,
    query: &str,
) -> Result<Vec<reference_domain::research::ReportId>, Failure> {
    let db = SqliteStore::reader(path).map_err(|_| Failure::Storage)?;
    Ok(db.reference_targets(member, query)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_storage::vectors::Cache;

    #[test]
    fn network_is_independent_of_a_damaged_vector_index() -> Result<(), Box<dyn std::error::Error>>
    {
        use reference_application::Library;
        use reference_domain::research::{ProjectSpec, ReportId};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("papers");
        samples::seed(&path)?;
        let work = &test_records(&path)?[0];
        let mut lib = Library::new(SqliteStore::open_existing(&path)?);
        let id = lib
            .start_research_project(
                ProjectSpec::new("Graph", "").ok_or("spec")?,
                &[ReportId::of(&work.citation_key).ok_or("report")?],
                &[],
                &[],
            )?
            .id;
        let scope = ScopeStamp::capture(&lib.research_snapshot(id)?, true);
        let sidecar = dir.path().join("papers.vectors.sqlite3");
        std::fs::write(&sidecar, b"unrelated")?;
        assert!(ModelSelection::capture(&path, false).is_err());
        let (output, _) = analyze(&path, &[work.id], Job::Graph(Vec::new()), false, &scope)?;
        assert!(matches!(output, Output::Graph(_)));
        assert_eq!(std::fs::read(&sidecar)?, b"unrelated");
        Ok(())
    }

    #[test]
    fn changing_the_model_selection_invalidates_a_proposal_before_writing()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("papers");
        samples::seed(&path)?;
        let observed = ModelSelection::capture(&path, false)?;
        let manual = ModelSelection::capture(&path, true)?;
        observed.verify(&path)?;
        Cache::open(&path)?.disable()?;
        assert_eq!(observed.verify(&path), Err(Failure::Stale));
        manual.verify(&path)?;
        Ok(())
    }
}
