//! Keep decisions, field selections and per-file consent bound to one preview.
use super::{Action, Decisions, Impact, Preview, Request, Selections, Status, Summary};
use reference_domain::reconcile::{Field, Selection};
use std::{sync::Arc, time::Duration};

#[cfg(test)]
mod tests;

/// One change to the current row. Field selection is distinct from replacing it.
#[derive(Clone, Copy)]
pub enum Edit {
    /// Use an action offered by the matching policy.
    Action(Action),
    /// Select only incoming values that fill blank fields.
    Fill,
    /// Change one field and re-evaluate dependent author metadata.
    Toggle(Field, bool),
    /// Remove the selected fields and skip this row.
    Clear,
    /// Give or revoke consent for an individual held attachment.
    Attachment(usize, bool),
}

/// Disjoint record counts plus attachment and identifier diagnostics.
#[derive(Default, Debug, Eq, PartialEq)]
pub struct Counts {
    /// Newly identified records.
    pub new: usize,
    /// Matches without a detected change.
    pub existing: usize,
    /// Records needing a decision.
    pub review: usize,
    /// Invalid input records.
    pub invalid: usize,
    /// Missing attachments, counted separately from records.
    pub missing: usize,
    /// Records with conflicting identifiers across the groups above.
    pub conflicts: usize,
}

impl Counts {
    fn add(&mut self, status: Status, missing: usize, conflict: bool) {
        match status {
            Status::New => self.new += 1,
            Status::Existing => self.existing += 1,
            Status::Invalid => self.invalid += 1,
            Status::Changed
            | Status::Ambiguous
            | Status::KeyConflict
            | Status::Trashed
            | Status::Merged => self.review += 1,
        }
        self.missing += missing;
        self.conflicts += usize::from(conflict);
    }
}

/// Editable decisions for one immutable source and destination.
pub struct Review {
    plan: Arc<Preview>,
    actions: Decisions,
    fields: Selections,
    counts: Counts,
}

impl Review {
    /// Resolve defaults and diagnostic counts in one pass over the input.
    pub fn new(plan: Arc<Preview>) -> Self {
        let mut counts = Counts::default();
        let actions = Decisions::from_statuses(plan.rows().map(|row| {
            counts.add(row.status, row.missing, row.identifier_conflict());
            row.status
        }));
        Self {
            plan,
            actions,
            fields: Selections::new(),
            counts,
        }
    }

    /// Read the preview including current attachment approvals.
    pub fn preview(&self) -> &Preview {
        &self.plan
    }

    /// Diagnostic counts independent of row selection.
    pub fn counts(&self) -> &Counts {
        &self.counts
    }

    /// Selected action for a row of this preview.
    pub fn action(&self, index: usize) -> Option<Action> {
        self.actions.get(index).copied()
    }

    /// Field selections are present only for reconciliations.
    pub fn selection(&self, index: usize) -> Option<&Selection> {
        self.fields.get(&index)
    }

    /// Whether any row has a partial replacement to confirm.
    pub fn has_selection(&self) -> bool {
        !self.fields.is_empty()
    }

    /// Check for conflicts against the exact source of these decisions.
    pub fn impact(&self) -> Impact {
        self.actions.impact(&self.plan)
    }

    /// Apply one valid edit. Reject stale choices before discarding any selection.
    pub fn edit(&mut self, index: usize, edit: Edit) -> Result<(), &'static str> {
        let stale = "import-stale";
        let row = self.plan.row(index).ok_or(stale)?;
        let mut picks = Selection::new();
        let action = match edit {
            Edit::Attachment(slot, approved) => {
                if self.action(index) != Some(Action::Keep) {
                    return Err(stale);
                }
                return Arc::make_mut(&mut self.plan).approve_attachment(index, slot, approved);
            }
            Edit::Action(action) => {
                // Reconciliation requires explicit fields, never a whole-row action.
                row.status
                    .decision(action, false, self.plan.pdf_retry(index))
                    .ok_or(stale)?;
                action
            }
            Edit::Clear => Action::Skip,
            Edit::Fill | Edit::Toggle(..) if self.plan.pdf_retry(index) => return Err(stale),
            Edit::Fill => {
                picks = row.fill_blanks();
                if picks.is_empty() {
                    return Err(stale);
                }
                Action::Reconcile
            }
            Edit::Toggle(field, on) => {
                picks = self.selection(index).cloned().unwrap_or_default();
                if on {
                    picks.insert(field);
                } else if !picks.remove(&field) {
                    return Err(stale);
                }
                // Toggling authors can invalidate previously linked fields.
                let available = row
                    .changes(&picks)
                    .into_iter()
                    .map(|c| c.field)
                    .collect::<Selection>();
                if on && !available.contains(&field) {
                    return Err(stale);
                }
                picks.retain(|field| available.contains(field));
                if picks.is_empty() {
                    Action::Skip
                } else {
                    Action::Reconcile
                }
            }
        };
        *self.actions.get_mut(index).ok_or(stale)? = action;
        if action != Action::Keep && row.identifier_conflict() {
            Arc::make_mut(&mut self.plan).clear_row_approvals(index);
        }
        if picks.is_empty() {
            self.fields.remove(&index);
        } else {
            self.fields.insert(index, picks);
        }
        Ok(())
    }

    /// Skip every row and revoke every partial replacement and file approval.
    pub fn skip_all(&mut self) {
        self.actions.skip_all();
        self.fields.clear();
        Arc::make_mut(&mut self.plan).clear_approvals();
    }

    /// Return to the original defaults without retaining individual approvals.
    pub fn defaults(&mut self) {
        self.fields.clear();
        Arc::make_mut(&mut self.plan).clear_approvals();
        self.actions = Decisions::defaults(&self.plan);
    }

    /// Freeze these decisions without allowing later edits to change the request.
    pub fn request(&self, confirmed: bool) -> Option<Request> {
        Request::approved(
            self.plan.clone(),
            self.actions.snapshot(),
            self.fields.clone(),
            confirmed,
        )
    }
}

/// Outcome recorded by storage. A late click on Cancel cannot change it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Completion {
    /// Every row has been processed, including deliberate skips.
    Done,
    /// Unresolved rows or files need attention.
    Issues,
    /// The transfer stopped with work remaining.
    Stopped,
}

impl From<&Summary> for Completion {
    fn from(summary: &Summary) -> Self {
        if summary.stopped {
            Self::Stopped
        } else if summary.failed > 0
            || summary.review > 0
            || summary.missing > 0
            || summary.pending > 0
        {
            Self::Issues
        } else {
            Self::Done
        }
    }
}

impl Completion {
    /// Threshold and preference apply only to successful imports.
    pub fn notify(self, elapsed: Duration, enabled: bool, threshold: u64) -> bool {
        self != Self::Done || (enabled && elapsed >= Duration::from_secs(threshold))
    }
}
