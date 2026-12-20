//! Selection for bulk classification is restricted to visible results.

use reference_domain::{LabelId, ReferenceId};
use std::collections::BTreeSet;

/// Checked rows are independent of the work open in the bibliography editor.
#[derive(Default)]
pub(crate) struct Selection {
    /// Works checked on this page.
    pub(crate) checked: BTreeSet<ReferenceId>,
    links: BTreeSet<(ReferenceId, LabelId)>,
}

impl Selection {
    /// Replace the page's classification snapshot without retaining invisible targets.
    pub(crate) fn refresh(
        &mut self,
        visible: impl IntoIterator<Item = ReferenceId>,
        links: Vec<(ReferenceId, LabelId)>,
    ) {
        let visible: BTreeSet<_> = visible.into_iter().collect();
        self.checked.retain(|id| visible.contains(id));
        self.links = links.into_iter().collect();
    }

    /// Change the inclusion of a work in the next bulk operation.
    pub(crate) fn set(&mut self, work: ReferenceId, checked: bool) {
        if checked {
            self.checked.insert(work);
        } else {
            self.checked.remove(&work);
        }
    }

    /// Clear the checkboxes without changing library membership.
    pub(crate) fn clear(&mut self) {
        self.checked.clear();
    }

    /// Check a link using stable IDs, regardless of display names.
    pub(crate) fn contains(&self, work: ReferenceId, label: LabelId) -> bool {
        self.links.contains(&(work, label))
    }

    /// Disable actions that would not change the displayed page.
    pub(crate) fn can_change(&self, label: LabelId, assign: bool) -> bool {
        self.checked
            .iter()
            .any(|id| self.contains(*id, label) != assign)
    }

    /// Another writer may have changed any of the links since the last refresh.
    /// Apply the requested state to the entire selection in one transaction.
    pub(crate) fn targets(&self, label: LabelId, assign: bool) -> Vec<ReferenceId> {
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
    fn refreshing_the_page_discards_hidden_ids_but_keeps_visible_checks() {
        let mut selection = Selection::default();
        let (a, b, c) = (ReferenceId(1), ReferenceId(2), ReferenceId(3));
        selection.set(a, true);
        selection.set(b, true);
        selection.set(b, true);
        selection.refresh([b, c], vec![]);
        assert_eq!(selection.checked, BTreeSet::from([b]));
        selection.set(b, false);
        assert!(selection.checked.is_empty());
    }

    #[test]
    fn mixed_memberships_send_all_checked_ids_even_if_the_snapshot_is_stale() {
        let mut selection = Selection::default();
        let (a, b) = (ReferenceId(1), ReferenceId(2));
        let (x, y) = (LabelId(3), LabelId(4));
        selection.refresh([a, b], vec![(a, x), (a, y), (b, y)]);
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
