//! Review, save and transfer library-local citation lists.
use crate::{
    config,
    services::{
        batch,
        papers::{MAX_WORKS, Paper, Review},
        publishing::{Outcome, projects},
        snapshot::unchanged,
    },
};
use reference_citation::catalog::Catalog;
use reference_domain::{Reference, ReferenceId};
use std::{collections::BTreeMap, io, path::Path};

#[cfg(test)]
#[path = "paper_tests.rs"]
mod tests;

/// Read the complete draft and the new selection in a single snapshot. This
/// preserves current locators and membership across a changed library filter.
pub fn append_ids(
    works: &[Reference],
    selection: &[ReferenceId],
) -> Result<Vec<ReferenceId>, &'static str> {
    if selection.is_empty() {
        return Err("styles-pick");
    }
    let mut seen = std::collections::HashSet::new();
    let mut ids: Vec<_> = works
        .iter()
        .map(|work| work.id)
        .filter(|id| seen.insert(*id))
        .collect();
    let old = ids.len();
    ids.extend(selection.iter().copied().filter(|id| seen.insert(*id)));
    if works.len() + ids.len() - old > MAX_WORKS {
        return Err("paper-limit");
    }
    Ok(ids)
}

fn transfer_ids(
    db: &Path,
    works: &[Reference],
    active: Option<&Active>,
) -> Result<Vec<ReferenceId>, &'static str> {
    if let Some(active) = active {
        let settings = config::library(db).map_err(|_| "paper-read-error")?;
        if !active.current(&settings.papers) {
            return Err("paper-stale");
        }
    }
    if !unchanged(db, works) {
        return Err("paper-stale");
    }
    let mut seen = std::collections::HashSet::new();
    Ok(works
        .iter()
        .map(|work| work.id)
        .filter(|id| seen.insert(*id))
        .collect())
}

/// Name and expected library version of an open list.
#[derive(Clone)]
pub struct Active {
    /// Library-local name.
    pub name: String,
    /// Saved citation list revision.
    pub paper: Paper,
}

impl Active {
    /// An approved link follows this identity through edits.
    pub fn identity(&self) -> Option<&str> {
        self.paper.identity.as_deref()
    }

    /// Compare against an existing catalog.
    pub fn current(&self, saved: &BTreeMap<String, Paper>) -> bool {
        saved.get(&self.name) == Some(&self.paper)
    }
}

// Saving under a new name creates an independent manuscript. Legacy papers
// acquire an ID only on an explicit save, never from a read or preview.
fn with_identity(mut next: Paper, expected: Option<&Paper>) -> io::Result<Paper> {
    next.identity = Some(match expected.and_then(|paper| paper.identity.clone()) {
        Some(id) => id,
        None => crate::services::papers::new_identity()?,
    });
    Ok(next)
}

fn write(
    db: &Path,
    name: &str,
    expected: Option<&Paper>,
    replacement: Option<&Paper>,
) -> io::Result<()> {
    config::update_library(db, |library| {
        if library.papers.get(name) != expected {
            return Err(io::ErrorKind::AlreadyExists.into());
        }
        if let Some(paper) = replacement {
            library.papers.insert(name.into(), paper.clone());
        } else {
            library.papers.remove(name);
        }
        Ok(())
    })
}

/// Compare the actual target revisions: a second change while reviewing must
/// not be accepted just because the replacement is also newer than the pin.
#[derive(Debug, PartialEq, Eq)]
pub enum StyleState {
    /// Unchanged style.
    Ready,
    /// Different revision under the same ID.
    Changed(String),
    /// Replacement requiring explicit approval.
    Fallback { id: String, revision: String },
    /// Neither the original nor the replacement is usable.
    Unavailable,
}

impl StyleState {
    /// Approved style identity, if available.
    pub fn style_id<'a>(&'a self, paper: &'a Paper) -> Option<&'a str> {
        match self {
            Self::Ready | Self::Changed(_) => Some(&paper.style),
            Self::Fallback { id, .. } => Some(id),
            Self::Unavailable => None,
        }
    }
}

fn availability(catalog: &Catalog, paper: &Paper, fallback: &str) -> StyleState {
    match catalog.resolve(&paper.style) {
        Ok(current) if current.revision == paper.revision => StyleState::Ready,
        Ok(current) => StyleState::Changed(current.revision),
        Err(_) => match catalog.resolve(fallback) {
            Ok(current) => StyleState::Fallback {
                id: fallback.into(),
                revision: current.revision,
            },
            Err(_) => StyleState::Unavailable,
        },
    }
}

/// All differences that require review before activation.
#[derive(PartialEq)]
pub struct Comparison {
    /// Reference differences.
    pub review: Review,
    /// A saved source may no longer exist.
    pub source_error: Option<&'static str>,
    /// Current name of the originating selection.
    pub source_name: Option<String>,
    /// Current style revision information.
    pub style: StyleState,
}

fn compare(
    db: &Path,
    settings: &config::LibraryConfig,
    paper: &Paper,
    catalog: &Catalog,
    fallback: &str,
) -> Result<Comparison, &'static str> {
    let source = paper
        .origin
        .as_ref()
        .map(|origin| batch::live_ids(db, origin))
        .transpose();
    let (ids, source_error) = match source {
        Ok(ids) => (ids, None),
        Err(message) => (None, Some(message)),
    };
    Ok(Comparison {
        review: paper
            .review(db, ids.as_deref())
            .map_err(|_| "paper-read-error")?,
        style: availability(catalog, paper, fallback),
        source_error,
        source_name: paper
            .origin
            .as_ref()
            .and_then(|origin| origin.current_name(settings))
            .map(str::to_owned),
    })
}

/// Include new members only with consent and never assign them old locators.
pub fn resolve_members(
    mut review: Review,
    include_new: bool,
) -> Option<(Vec<Reference>, Vec<String>)> {
    if include_new {
        review.works.append(&mut review.added);
        review.pages.resize(review.works.len(), String::new());
    }
    (1..=MAX_WORKS)
        .contains(&review.works.len())
        .then_some((review.works, review.pages))
}

/// Saved list checked against the current library and catalog.
pub struct Inspection {
    /// Displayed name.
    pub name: String,
    /// Verified list revision.
    pub paper: Paper,
    /// Changes to review.
    pub comparison: Comparison,
    /// Compatible replacements for a missing source.
    pub alternatives: Vec<batch::Target>,
    /// Catalog used for this comparison.
    pub catalog: Catalog,
}

/// Re-evaluate membership and style against the expected saved list.
pub fn inspect(db: &Path, name: String, paper: Paper, fallback: &str) -> Outcome<Inspection> {
    let settings = config::library(db).map_err(|_| "paper-read-error")?;
    if settings.papers.get(&name) != Some(&paper) {
        return Err("paper-stale");
    }
    let catalog = Catalog::open(super::catalog_dir()).map_err(|_| "styles-catalog")?;
    let comparison = compare(db, &settings, &paper, &catalog, fallback)?;
    let alternatives = if comparison.source_error.is_some()
        && let Some(origin) = &paper.origin
    {
        let (searches, views) = batch::targets(&settings);
        searches
            .into_iter()
            .chain(views)
            .filter(|target| target.compatible(origin))
            .collect()
    } else {
        Vec::new()
    };
    Ok(Inspection {
        alternatives,
        name,
        paper,
        comparison,
        catalog,
    })
}

/// Explicit list management versus preserving unsaved changes before leaving.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Save {
    /// The user selected an action from the list manager.
    Explicit,
    /// The previous draft must still resolve its reviewed style before closing.
    BeforeClose,
}

/// Recheck the expected list and records before a single conditional write.
/// Passing no replacement removes the expected list.
pub fn persist(
    db: &Path,
    name: &str,
    expected: Option<&Paper>,
    replacement: Option<Paper>,
    works: &[Reference],
    mode: Save,
) -> Outcome<Option<Paper>> {
    let next = if let Some(paper) = replacement {
        if mode == Save::BeforeClose {
            let style = Catalog::open(super::catalog_dir())
                .and_then(|catalog| catalog.resolve(&paper.style))
                .map_err(|_| "paper-no-style")?;
            if style.revision != paper.revision {
                return Err("paper-stale");
            }
        }
        if !paper.matches_works(works) || !unchanged(db, works) {
            return Err("paper-stale");
        }
        Some(with_identity(paper, expected).map_err(|_| "paper-save-error")?)
    } else {
        expected.ok_or("paper-stale")?;
        None
    };
    write(db, name, expected, next.as_ref()).map_err(|error| {
        if error.kind() != io::ErrorKind::AlreadyExists {
            "paper-save-error"
        } else if expected.is_none() && mode == Save::BeforeClose {
            "paper-name-used"
        } else {
            "paper-stale"
        }
    })?;
    Ok(next)
}

/// Check the original list and prepare a project addition.
pub fn preview_transfer(
    db: &Path,
    works: &[Reference],
    active: Option<&Active>,
    project: &projects::Project,
) -> Outcome<projects::Review> {
    let ids = transfer_ids(db, works, active)?;
    projects::preview(db, project, projects::Change::Add(ids))
}

/// Require the same source and addition before applying the reviewed revision.
pub fn transfer(
    db: &Path,
    works: &[Reference],
    active: Option<&Active>,
    review: &projects::Review,
) -> Outcome<String> {
    let current = preview_transfer(db, works, active, review.before())?;
    if current != *review {
        return Err("paper-stale");
    }
    projects::apply(db, review)?;
    Ok(review.before().name.clone())
}
