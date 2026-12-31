//! Research use cases own their connections. The UI only receives owned results.
pub(crate) mod catalog;
mod commands;
#[cfg(test)]
pub(crate) use self::commands::candidates;
pub(crate) use self::commands::execute;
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
    let mut db = SqliteStore::open_existing(path).map_err(|_| Failure::Storage)?;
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
    project::{ContentStamps, ResearchSnapshot},
    research::ProjectId,
    worksheet::{Field, Revisions, View},
};

pub(crate) fn snapshot(path: &Path, project: ProjectId) -> Result<ResearchSnapshot, Failure> {
    let db = SqliteStore::open_existing(path).map_err(|_| Failure::Storage)?;
    Ok(reference_application::Library::new(db).research_snapshot(project)?)
}

/// Capture inputs without retaining a second copy of abstracts or cell text.
#[derive(PartialEq, Eq)]
pub(crate) struct ScopeStamp {
    project: ProjectId,
    pub content: ContentStamps,
    view: Option<(Vec<Field>, Vec<View>, Revisions)>,
}

impl ScopeStamp {
    pub(crate) fn capture(book: &ResearchSnapshot, visible: bool) -> Self {
        Self {
            project: book.project.id,
            content: book.content.clone(),
            view: visible.then(|| {
                (
                    book.fields.clone(),
                    book.views.clone(),
                    book.revisions.clone(),
                )
            }),
        }
    }
    pub(crate) fn verify(&self, path: &Path) -> Result<(), Failure> {
        let current = snapshot(path, self.project)?;
        if *self == Self::capture(&current, self.view.is_some()) {
            Ok(())
        } else {
            Err(Failure::Stale)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_storage::vectors::Cache;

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
