//! Restrict field reconciliation to verified local matches.
use super::plan::{CONFLICT, PreviewRow};
use crate::Result;
use reference_domain::{
    Bibliography,
    reconcile::{self, Choice, Selection},
};

impl PreviewRow {
    fn verified_work(&self) -> Option<&Bibliography> {
        if !self.verified {
            return None;
        }
        Some(&self.existing.as_ref()?.bibliography)
    }

    /// Options depend on whether the incoming author list has been chosen.
    pub fn changes(&self, selected: &Selection) -> Vec<Choice> {
        self.verified_work()
            .map(|current| reconcile::choices(current, &self.record.work, selected))
            .unwrap_or_default()
    }

    /// Propose non-destructive additions only, without committing anything.
    pub fn fill_blanks(&self) -> Selection {
        self.verified_work()
            .map(|current| reconcile::fill_blanks(current, &self.record.work))
            .unwrap_or_default()
    }

    /// Resolve the exact result, rejecting empty, unsupported or stale choices.
    pub fn reconciled(&self, selected: &Selection) -> Result<Bibliography> {
        let current = self.verified_work().ok_or(CONFLICT)?;
        reconcile::apply(current, &self.record.work, selected).ok_or(CONFLICT)
    }
}
