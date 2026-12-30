//! Library-local, named citation sets. Live sources suggest changes only.
mod dialog;
mod guard;
#[cfg(test)]
mod tests;
mod transfer;

use super::{Catalog, Manager, SqliteStore, batch, config, label};
use crate::papers::{Paper, Review, Sites};
use reference_domain::{Reference, ReferenceId};
use std::{collections::BTreeMap, io, path::Path};

/// An external selection starts a new work session. In-window refresh and
/// explicit selection corrections instead preserve the manuscript binding.
pub(super) enum Reload {
    Launch,
    Reconcile,
    Append,
    Discard,
}

impl Reload {
    /// Live batches can lose works, while re-reading the same IDs is lossless.
    pub(super) fn replaces(&self, works: &[Reference], ids: &[ReferenceId], batch: bool) -> bool {
        if matches!(self, Self::Launch) || batch {
            return true;
        }
        let retained: std::collections::HashSet<_> = ids.iter().copied().collect();
        let current: std::collections::HashSet<_> = works.iter().map(|work| work.id).collect();
        if matches!(self, Self::Append) {
            return !current.is_subset(&retained);
        }
        retained != current
    }

    /// Compute before reconciliation, but only detach after a successful read.
    pub(super) fn retains_paper(&self, sample: bool, batch: bool) -> bool {
        matches!(self, Self::Reconcile | Self::Append | Self::Discard) && !sample && !batch
    }
}

// Read the complete draft and the new selection in a single snapshot. This
// preserves current locators and membership across a changed library filter.
pub(super) fn append_ids(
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
    if works.len() + ids.len() - old > crate::papers::MAX_WORKS {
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

/// Only user-editable state participates in the unsaved-changes prompt.
/// Bibliographic corrections are reviewed separately when reloading.
pub(super) struct Checkpoint {
    rows: Vec<(ReferenceId, String)>,
    pages: Vec<String>,
    sites: Sites,
    style: String,
    locale: String,
}

impl Checkpoint {
    fn new(
        works: &[Reference],
        pages: &[String],
        sites: &Sites,
        style: &str,
        locale: &str,
    ) -> Self {
        Self {
            rows: works
                .iter()
                .map(|work| (work.id, work.citation_key.as_str().to_owned()))
                .collect(),
            pages: pages.to_vec(),
            sites: sites.clone(),
            style: style.into(),
            locale: locale.into(),
        }
    }

    fn saved(paper: &Paper) -> Self {
        Self {
            rows: paper
                .entries
                .iter()
                .map(|e| (ReferenceId(e.id), e.key.clone()))
                .collect(),
            pages: paper.entries.iter().map(|e| e.page.clone()).collect(),
            sites: paper
                .entries
                .iter()
                .enumerate()
                .filter_map(|(i, e)| e.new_site.then_some(i))
                .collect(),
            style: paper.style.clone(),
            locale: paper.locale.clone(),
        }
    }

    pub(super) fn reconcile(
        &self,
        fresh: Vec<Reference>,
    ) -> Result<super::manuscript::Manuscript, &'static str> {
        super::manuscript::reconcile_rows(
            self.rows.iter().map(|(id, key)| (*id, key.as_str())),
            &self.pages,
            &self.sites,
            0,
            fresh,
        )
    }

    pub(super) fn restore_style(&self, style: &mut String, locale: &mut String) {
        style.clone_from(&self.style);
        locale.clone_from(&self.locale);
    }

    fn changed(
        &self,
        works: &[Reference],
        pages: &[String],
        sites: &Sites,
        style: &str,
        locale: &str,
    ) -> bool {
        self.style != style
            || self.locale != locale
            || self.pages != pages
            || &self.sites != sites
            || !self
                .rows
                .iter()
                .map(|(id, _)| *id)
                .eq(works.iter().map(|w| w.id))
    }
}

#[derive(Clone)]
pub(super) struct Active {
    pub(super) name: String,
    paper: Paper,
}

impl Active {
    pub(super) fn identity(&self) -> Option<&str> {
        self.paper.identity.as_deref()
    }

    fn current(&self, saved: &BTreeMap<String, Paper>) -> bool {
        saved.get(&self.name) == Some(&self.paper)
    }
}

fn detach_deleted(active: &mut Option<Active>, checkpoint: &mut Option<Checkpoint>, name: &str) {
    if let Some(deleted) = active.take_if(|paper| paper.name == name) {
        // Deletion releases the name, but the working copy is still unsaved.
        checkpoint.get_or_insert_with(|| Checkpoint::saved(&deleted.paper));
    }
}

// Saving under a new name creates an independent manuscript. Legacy papers
// acquire an ID only on an explicit save, never from a read or preview.
fn with_identity(mut next: Paper, expected: Option<&Paper>) -> io::Result<Paper> {
    next.identity = Some(match expected.and_then(|paper| paper.identity.clone()) {
        Some(id) => id,
        None => crate::papers::new_identity()?,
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

pub(super) fn unchanged(db: &Path, works: &[Reference]) -> bool {
    let Some(works) = super::manuscript::distinct(works) else {
        return false;
    };
    let ids = works.iter().map(|r| r.id).collect::<Vec<_>>();
    !ids.is_empty()
        && SqliteStore::read_selection(db, &ids).is_ok_and(|rows| rows.as_slice() == works.as_ref())
}

// Compare the actual target revisions: a second change while reviewing must
// not be accepted just because the replacement is also newer than the pin.
#[derive(Debug, PartialEq, Eq)]
enum StyleState {
    Ready,
    Changed(String),
    Fallback { id: String, revision: String },
    Unavailable,
}

impl StyleState {
    fn style_id<'a>(&'a self, paper: &'a Paper) -> Option<&'a str> {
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

#[derive(PartialEq)]
struct Comparison {
    review: Review,
    source_error: Option<&'static str>,
    source_name: Option<String>,
    style: StyleState,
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

fn empty_notice(review: &Review) -> Option<&'static str> {
    if !review.works.is_empty() {
        None
    } else if review.added.is_empty() {
        Some("paper-no-items")
    } else {
        Some("paper-only-new")
    }
}

// Refuse before overwriting the working copy when the main window could no
// longer render the approved manuscript.
fn activation_error(db: &Path, active_db: &Path, ready: bool, trash: bool) -> Option<&'static str> {
    if db != active_db || !ready {
        Some("paper-stale")
    } else {
        trash.then_some("paper-trash")
    }
}

fn resolve_members(mut review: Review, include_new: bool) -> Option<(Vec<Reference>, Vec<String>)> {
    if include_new {
        review.works.append(&mut review.added);
        review.pages.resize(review.works.len(), String::new());
    }
    (1..=1_000)
        .contains(&review.works.len())
        .then_some((review.works, review.pages))
}

impl Manager {
    /// Start a new anonymous draft only after a successful read.
    pub(super) fn checkpoint(&mut self) {
        self.runtime.checkpoint = (!self.sample).then(|| {
            Checkpoint::new(
                &self.works,
                &self.pages,
                &self.sites,
                &self.selected,
                &self.locale,
            )
        });
    }

    fn bind(&mut self, active: Active) {
        self.runtime.checkpoint = Some(Checkpoint::saved(&active.paper));
        self.runtime.paper = Some(active);
        self.runtime.batch = None;
    }

    pub(super) fn dirty(&self) -> bool {
        !self.sample
            && self.runtime.checkpoint.as_ref().is_some_and(|saved| {
                saved.changed(
                    &self.works,
                    &self.pages,
                    &self.sites,
                    &self.selected,
                    &self.locale,
                )
            })
    }

    fn capture(&self) -> Option<Paper> {
        let origin = self
            .runtime
            .paper
            .as_ref()
            .and_then(|active| active.paper.origin.clone())
            .or_else(|| self.runtime.batch.as_ref().and_then(batch::Source::origin));
        Paper::capture(
            &self.works,
            &self.pages,
            &self.sites,
            &self.selected,
            &self.runtime.rendered_revision,
            &self.locale,
            origin,
        )
    }
}
