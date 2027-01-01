//! Library-local, named citation sets. Live sources suggest changes only.
mod dialog;
mod guard;
#[cfg(test)]
mod tests;
mod transfer;

use super::{Manager, batch, config, label};
use crate::services::operations::formatting::paper::{
    self, Comparison, Inspection, StyleState, resolve_members,
};
pub(super) use crate::services::operations::formatting::paper::{Active, append_ids};
use crate::ui::papers::{Paper, Review, Sites};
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
                .map(|work| (work.id, work.citation_key.publication().to_owned()))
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
                .map(|(id, key)| (*id, key.as_str()))
                .eq(works.iter().map(|w| (w.id, w.citation_key.publication())))
    }
}

fn detach_deleted(active: &mut Option<Active>, checkpoint: &mut Option<Checkpoint>, name: &str) {
    if let Some(deleted) = active.take_if(|paper| paper.name == name) {
        // Deletion releases the name, but the working copy is still unsaved.
        checkpoint.get_or_insert_with(|| Checkpoint::saved(&deleted.paper));
    }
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
