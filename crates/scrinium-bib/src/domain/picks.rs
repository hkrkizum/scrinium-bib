//! Ordered selection across the complete library result set.
use reference_domain::ReferenceId;
use std::collections::HashSet;

/// The citation order, anchor and membership index change as one unit.
#[derive(Default)]
pub struct Picks {
    ids: Vec<ReferenceId>,
    anchor: Option<ReferenceId>,
    members: HashSet<ReferenceId>,
}

impl Picks {
    /// Borrow the ordered IDs without exposing the membership index to changes.
    pub fn ids(&self) -> &[ReferenceId] {
        &self.ids
    }

    /// Check whether a visible work is selected.
    pub fn contains(&self, id: ReferenceId) -> bool {
        self.members.contains(&id)
    }

    /// Select or toggle one work, or extend in either direction from the anchor.
    pub fn pick(&mut self, ids: &[ReferenceId], pos: usize, extend: bool, toggle: bool) {
        let Some(&target) = ids.get(pos) else {
            return;
        };
        if !toggle {
            self.ids.clear();
            self.members.clear();
        }
        if extend
            && let Some(anchor) = self
                .anchor
                .and_then(|id| ids.iter().position(|entry| *entry == id))
        {
            let range = anchor.min(pos)..=anchor.max(pos);
            for index in range {
                let id = ids[if anchor <= pos {
                    index
                } else {
                    anchor - (index - pos)
                }];
                if self.members.insert(id) {
                    self.ids.push(id);
                }
            }
        } else {
            self.anchor = Some(target);
            if self.members.insert(target) {
                self.ids.push(target);
            } else {
                self.members.remove(&target);
                self.ids.retain(|id| *id != target);
            }
        }
        self.compact();
    }

    /// Keep only works that are still in the result set.
    pub fn retain(&mut self, ids: &[ReferenceId]) {
        if self.ids.is_empty() {
            return;
        }
        // The common single-row case needs no allocation. For a range, hash
        // only matching picks instead of duplicating the entire result set.
        if self.ids.len() == 1 {
            self.members.retain(|id| ids.contains(id));
        } else {
            self.members = ids
                .iter()
                .copied()
                .filter(|id| self.members.contains(id))
                .collect();
        }
        self.ids.retain(|id| self.members.contains(id));
        // A toggled-off anchor can still start the next Shift selection.
        self.anchor = self
            .anchor
            .filter(|id| self.members.contains(id) || ids.contains(id));
        self.compact();
    }

    fn compact(&mut self) {
        // Keep headroom for nearby Shift selections, but release large ranges.
        let limit = self.ids.len().max(64).saturating_mul(4);
        if self.ids.capacity() > limit {
            self.ids.shrink_to_fit();
        }
        if self.members.capacity() > limit {
            self.members.shrink_to_fit();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reducing_a_large_selection_releases_order_and_membership_capacity() {
        let ids: Vec<_> = (1..=100_000).map(ReferenceId).collect();
        for by_filter in [true, false] {
            let mut picks = Picks::default();
            picks.pick(&ids, 0, false, false);
            picks.pick(&ids, 99_999, true, false);
            assert_eq!(picks.ids.len(), 100_000);
            if by_filter {
                picks.retain(&ids[..1]);
            } else {
                picks.pick(&ids, 0, false, false);
            }
            assert_eq!(picks.ids, [ids[0]]);
            assert!(picks.contains(ids[0]));
            assert!(!picks.contains(ids[1]));
            assert!(picks.ids.capacity() <= 256);
            assert!(picks.members.capacity() <= 256);
        }
    }

    #[test]
    fn filtering_preserves_a_visible_toggled_anchor_and_drops_a_hidden_one() {
        let ids = [ReferenceId(3), ReferenceId(1), ReferenceId(2)];
        let mut picks = Picks::default();
        picks.pick(&ids, 0, false, false);
        picks.pick(&ids, 1, false, true);
        picks.pick(&ids, 1, false, true);
        picks.retain(&ids);
        assert_eq!(picks.ids, [ids[0]]);
        picks.pick(&ids, 2, true, false);
        assert_eq!(picks.ids, [ids[1], ids[2]]);
        picks.retain(&ids[2..]);
        assert_eq!(picks.anchor, None);
        picks.retain(&ids[..2]);
        assert!(picks.ids.is_empty());
        assert!(!picks.contains(ids[2]));
    }

    #[test]
    fn citations_keep_individual_and_reverse_range_selection_order() {
        let ids = [ReferenceId(3), ReferenceId(1), ReferenceId(2)];
        let mut selection = Picks::default();
        selection.pick(&ids, 2, false, false);
        selection.pick(&ids, 0, false, true);
        assert_eq!(selection.ids, [ids[2], ids[0]]);
        selection.pick(&ids, 1, true, false);
        assert_eq!(selection.ids, [ids[0], ids[1]]);
        selection.pick(&ids, 2, false, false);
        selection.pick(&ids, 0, true, false);
        assert_eq!(selection.ids, [ids[2], ids[1], ids[0]]);
        selection.retain(&[ids[0], ids[2]]);
        assert_eq!(selection.ids, [ids[2], ids[0]]);
    }
}
