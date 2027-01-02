//! Editor and bulk actions are restricted to visible works and current trash entries.

use reference_domain::{LabelId, ReferenceId, TrashEntry};
use std::collections::{BTreeMap, BTreeSet};

/// F2 can infer a target for a single search result, not a single row on the last page.
pub fn edit_target(
    selected: Option<ReferenceId>,
    total: u64,
    visible: impl IntoIterator<Item = ReferenceId>,
) -> Option<ReferenceId> {
    visible
        .into_iter()
        .find(|&id| total == 1 || selected == Some(id))
}

/// Checked rows are independent of the work open in the bibliography editor.
#[derive(Default)]
pub struct Selection {
    /// Works checked on this page.
    pub checked: BTreeSet<ReferenceId>,
    links: BTreeSet<(ReferenceId, LabelId)>,
    trash: BTreeMap<ReferenceId, TrashEntry>,
    pending_delete: Option<Vec<TrashEntry>>,
}

impl Selection {
    /// Replace the page's classification snapshot without retaining invisible targets.
    pub fn refresh(
        &mut self,
        visible: impl IntoIterator<Item = ReferenceId>,
        links: Vec<(ReferenceId, LabelId)>,
        entries: Vec<TrashEntry>,
    ) {
        self.cancel_delete();
        let visible: BTreeSet<_> = visible.into_iter().collect();
        let trash: BTreeMap<_, _> = entries.into_iter().map(|e| (e.work_id(), e)).collect();
        self.checked
            .retain(|id| visible.contains(id) && self.trash.get(id) == trash.get(id));
        self.trash = trash;
        self.links = links.into_iter().collect();
    }

    /// Change the inclusion of a work in the next bulk operation.
    pub fn set(&mut self, work: ReferenceId, checked: bool) {
        self.cancel_delete();
        if checked {
            self.checked.insert(work);
        } else {
            self.checked.remove(&work);
        }
    }

    /// Clear the checkboxes without changing library membership.
    pub fn clear(&mut self) {
        self.cancel_delete();
        self.checked.clear();
    }

    /// Never act on a partial selection or infer a trash entry from a work ID.
    pub fn trash_targets(&self) -> Option<Vec<TrashEntry>> {
        if self.checked.is_empty() {
            return None;
        }
        self.checked
            .iter()
            .map(|work_id| self.trash.get(work_id).copied())
            .collect()
    }

    /// Capture exactly what is about to be confirmed.
    pub fn request_delete(&mut self) {
        self.pending_delete = self.trash_targets();
    }

    /// Whether to display the irreversible action and its warning.
    pub fn confirming_delete(&self) -> bool {
        self.pending_delete.is_some()
    }

    /// A new query or selection always requires fresh confirmation.
    pub fn cancel_delete(&mut self) {
        self.pending_delete = None;
    }

    /// Consume the confirmation once, only if the selection still matches.
    pub fn confirm_delete(&mut self) -> Option<Vec<TrashEntry>> {
        let pending = self.pending_delete.take()?;
        self.trash_targets().filter(|entries| *entries == pending)
    }

    /// Check a link using stable IDs, regardless of display names.
    pub fn contains(&self, work: ReferenceId, label: LabelId) -> bool {
        self.links.contains(&(work, label))
    }

    /// Disable actions that would not change the displayed page.
    pub fn can_change(&self, label: LabelId, assign: bool) -> bool {
        self.checked
            .iter()
            .any(|id| self.contains(*id, label) != assign)
    }

    /// Another writer may have changed any of the links since the last refresh.
    /// Apply the requested state to the entire selection in one transaction.
    pub fn targets(&self, label: LabelId, assign: bool) -> Vec<ReferenceId> {
        if self.can_change(label, assign) {
            self.checked.iter().copied().collect()
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn editing_follows_the_selected_id_across_pages_and_sort_orders() {
        let (a, b) = (ReferenceId(1), ReferenceId(2));
        assert_eq!(edit_target(Some(a), 51, [b]), None);
        assert_eq!(edit_target(Some(a), 51, [b, a]), Some(a));
        assert_eq!(edit_target(None, 51, [b]), None);
        assert_eq!(edit_target(None, 1, [b]), Some(b));
    }

    #[test]
    fn deletion_needs_a_second_action_for_the_same_selection() {
        let mut selection = Selection::default();
        let (a, b) = (ReferenceId(1), ReferenceId(2));
        let session = reference_domain::TrashSession::default();
        let first = session.issue(a, 17);
        let second = session.issue(b, 18);
        selection.refresh([a, b], vec![], vec![first, second]);
        selection.set(a, true);
        assert_eq!(selection.trash_targets(), Some(vec![first]));
        assert!(selection.confirm_delete().is_none());
        selection.request_delete();
        selection.set(b, true);
        assert!(selection.confirm_delete().is_none());
        selection.request_delete();
        selection.cancel_delete();
        assert!(selection.confirm_delete().is_none());
        selection.request_delete();
        assert_eq!(selection.confirm_delete(), Some(vec![first, second]));
        assert!(selection.confirm_delete().is_none());
    }

    #[test]
    fn reloading_the_page_invalidates_confirmation_and_replaced_trash_entries() {
        let mut selection = Selection::default();
        let a = ReferenceId(1);
        let session = reference_domain::TrashSession::default();
        let entry = session.issue(a, 17);
        selection.refresh([a], vec![], vec![entry]);
        selection.set(a, true);
        selection.request_delete();
        selection.refresh([a], vec![], vec![entry]);
        assert!(selection.confirm_delete().is_none());
        assert_eq!(selection.trash_targets(), Some(vec![entry]));
        selection.refresh([a], vec![], vec![session.issue(a, 18)]);
        assert!(selection.checked.is_empty());
        assert!(selection.trash_targets().is_none());
        selection.refresh([a], vec![], vec![]);
        selection.set(a, true);
        selection.request_delete();
        assert!(selection.confirm_delete().is_none());
    }

    #[test]
    fn equal_row_numbers_from_another_session_invalidate_checked_items() {
        let a = ReferenceId(1);
        let mut selection = Selection::default();
        let receipt = || reference_domain::TrashSession::default().issue(a, 17);
        selection.refresh([a], vec![], vec![receipt()]);
        selection.set(a, true);
        selection.request_delete();
        selection.refresh([a], vec![], vec![receipt()]);
        assert!(selection.checked.is_empty());
        assert!(selection.confirm_delete().is_none());
    }

    #[test]
    fn refreshing_the_page_discards_hidden_ids_but_keeps_visible_checks() {
        let mut selection = Selection::default();
        let (a, b, c) = (ReferenceId(1), ReferenceId(2), ReferenceId(3));
        selection.set(a, true);
        selection.set(b, true);
        selection.set(b, true);
        selection.refresh([b, c], vec![], vec![]);
        assert_eq!(selection.checked, BTreeSet::from([b]));
        selection.set(b, false);
        assert!(selection.checked.is_empty());
    }

    #[test]
    fn mixed_memberships_send_all_checked_ids_even_if_the_snapshot_is_stale() {
        let mut selection = Selection::default();
        let (a, b) = (ReferenceId(1), ReferenceId(2));
        let (x, y) = (LabelId(3), LabelId(4));
        selection.refresh([a, b], vec![(a, x), (a, y), (b, y)], vec![]);
        selection.set(a, true);
        selection.set(b, true);
        assert_eq!(selection.targets(x, true), [a, b]);
        assert_eq!(selection.targets(x, false), [a, b]);
        assert!(selection.targets(y, true).is_empty());
        assert_eq!(selection.targets(y, false), [a, b]);
        selection.clear();
        assert!(selection.targets(x, false).is_empty());
        assert!(selection.contains(a, x));
    }
}
