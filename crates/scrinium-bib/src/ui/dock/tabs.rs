//! Each tab belongs to exactly one editor group. Only that group's visible
//! editor changes when switching tabs or dismissing a panel.
use std::collections::BTreeSet;

pub(super) const HANDLE: f32 = 6.;
const MIN_GROUP: f32 = 440.;

#[derive(Default)]
pub(super) struct Tabs {
    pub(super) active: usize,
    pub(super) left: usize,
    pub(super) right: Option<usize>,
    other: BTreeSet<usize>,
    share: Option<f32>,
}

impl Tabs {
    pub(super) fn secondary(&self, i: usize) -> bool {
        self.other.contains(&i)
    }

    pub(super) fn select(&mut self, i: usize) {
        if self.secondary(i) {
            self.right = Some(i);
        } else {
            self.left = i;
        }
        self.active = i;
    }

    pub(super) fn pin(&mut self, index: usize) {
        if self.secondary(self.active) {
            self.other.insert(index);
        }
        self.select(index);
    }

    fn merge(&mut self) {
        self.other.clear();
        self.right = None;
        self.left = self.active;
        self.reset();
    }

    pub(super) fn split(&mut self, count: usize) {
        if self.right.is_some() {
            self.merge();
        } else if count > 1 {
            let right = if self.active == 0 {
                count - 1
            } else {
                self.active
            };
            self.other.insert(right);
            self.left = 0;
            self.right = Some(right);
        }
    }

    // Choose the nearest surviving tab on the same side, preferring the next.
    fn neighbor(&self, index: usize, count: usize) -> Option<usize> {
        (0..count)
            .filter(|&i| i != index && self.secondary(i) == self.secondary(index))
            .min_by_key(|&i| (index.abs_diff(i), i < index))
    }

    pub(super) fn move_across(&mut self, index: usize, count: usize) {
        let Some(right) = self.right else { return };
        let from_right = self.secondary(index);
        if let Some(next) = self.neighbor(index, count) {
            if from_right {
                self.other.remove(&index);
                if right == index {
                    self.right = Some(next);
                }
            } else {
                self.other.insert(index);
                if self.left == index {
                    self.left = next;
                }
            }
        } else {
            // Moving the only tab also moves the opposing group back.
            self.other = (0..count).filter(|i| !self.secondary(*i)).collect();
            self.right = Some(self.left);
            self.left = right;
        }
        self.select(index);
    }

    pub(super) fn remove(&mut self, index: usize, count: usize) -> bool {
        if index == 0 || index >= count {
            return false;
        }
        if index == self.left || self.right == Some(index) {
            let focus = self.active;
            if let Some(next) = self.neighbor(index, count) {
                self.select(next);
                if index != focus {
                    self.active = focus;
                }
            } else {
                self.active = if index == self.left {
                    self.right.unwrap_or(0)
                } else {
                    self.left
                };
                self.merge();
            }
        }
        let adjust = |i: usize| i - usize::from(i > index);
        self.active = adjust(self.active);
        self.left = adjust(self.left);
        self.right = self.right.map(adjust);
        self.other.remove(&index);
        self.other = self.other.iter().copied().map(adjust).collect();
        true
    }

    pub(super) fn widths(&self, window: f32) -> (f32, f32) {
        let room = (window - HANDLE).max(0.);
        let min = MIN_GROUP.min(room * 0.5);
        let left = (room * self.share.unwrap_or(0.5))
            .round()
            .clamp(min, room - min);
        (left, room - left)
    }

    pub(super) fn resize(&mut self, window: f32, x: f32) {
        let room = (window - HANDLE).max(1.);
        let min = MIN_GROUP.min(room * 0.5);
        self.share = Some((x - HANDLE * 0.5).clamp(min, room - min) / room);
    }

    pub(super) fn reset(&mut self) {
        self.share = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_strip_selects_only_its_own_tabs_and_pins_on_the_focused_side() {
        let mut t = Tabs::default();
        t.select(2);
        t.split(3);
        assert_eq!((t.left, t.right, t.active), (0, Some(2), 2));
        t.pin(3);
        t.select(1);
        assert_eq!((t.left, t.right, t.active), (1, Some(3), 1));
        t.select(2);
        assert_eq!((t.left, t.right), (1, Some(2)));
        t.split(4);
        assert_eq!((t.left, t.right), (2, None));
        assert!((0..4).all(|i| !t.secondary(i)));
    }

    #[test]
    fn close_preserves_siblings_and_only_merges_an_empty_group() {
        let mut t = Tabs::default();
        t.select(2);
        t.split(3);
        t.pin(3);
        assert!(!t.remove(0, 4));
        assert!(t.remove(2, 4));
        assert_eq!((t.left, t.right, t.active), (0, Some(2), 2));
        t.select(1);
        assert!(t.remove(1, 3));
        assert_eq!((t.left, t.right, t.active), (0, Some(1), 0));
        assert!(t.remove(1, 2));
        assert_eq!((t.left, t.right, t.active), (0, None, 0));
    }

    #[test]
    fn moving_to_the_other_group_never_empties_a_pane_or_duplicates_an_editor() {
        let mut t = Tabs::default();
        t.select(2);
        t.split(3);
        t.move_across(1, 3);
        assert_eq!((t.left, t.right, t.active), (0, Some(1), 1));
        t.move_across(0, 3);
        assert_eq!((t.left, t.right, t.active), (1, Some(0), 0));
        assert!(t.secondary(0) && !t.secondary(1) && !t.secondary(2));
        assert!(t.remove(1, 3));
        assert_eq!((t.left, t.right, t.active), (1, Some(0), 0));
        assert!(t.remove(1, 2));
        assert_eq!((t.left, t.right), (0, None));
        t.split(1);
        assert!(t.right.is_none());
    }

    #[test]
    fn switching_five_sessions_a_hundred_times_keeps_one_owner_per_tab() {
        for count in [1, 2, 5] {
            let mut tabs = Tabs::default();
            for i in 1..count {
                tabs.pin(i);
            }
            for i in 0..100 {
                tabs.select(i % count);
                tabs.split(count);
                assert_eq!(tabs.active, i % count);
                assert!(tabs.left < count);
                if let Some(right) = tabs.right {
                    assert!(right < count && right != tabs.left);
                    assert!(tabs.secondary(right));
                    assert!(!tabs.secondary(tabs.left));
                }
            }
            for i in (1..count).rev() {
                assert!(tabs.remove(i, i + 1));
            }
            assert_eq!((tabs.left, tabs.right, tabs.active), (0, None, 0));
        }
    }

    #[test]
    fn splitter_accounts_for_its_own_width_and_preserves_the_ratio_on_resize() {
        let mut t = Tabs::default();
        t.split(2);
        assert_eq!(t.widths(1600.), (797., 797.));
        t.resize(1600., 1000.);
        assert_eq!(t.widths(1600.), (997., 597.));
        assert_eq!(t.widths(1280.), (797., 477.));
        t.resize(1600., 5000.);
        assert_eq!(t.widths(1600.), (1154., 440.));
        t.resize(1600., -1.);
        assert_eq!(t.widths(1600.), (440., 1154.));
        t.reset();
        assert_eq!(t.widths(930.), (462., 462.));
        assert_eq!(t.widths(700.), (347., 347.));
    }
}
