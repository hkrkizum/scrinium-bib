//! Presentation rules shared by the source picker and the screening queue.
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filtered_queue_wraps_once_without_reopening_the_same_report() {
        let pending = [true, false, true, false];
        assert_eq!(next_open(&pending, None), Some(0));
        assert_eq!(next_open(&pending, Some(0)), Some(2));
        assert_eq!(next_open(&pending, Some(2)), Some(0));
        assert_eq!(next_open(&[true], Some(0)), None);
        assert_eq!(next_open(&[], None), None);
        assert_eq!(next_open(&[false], None), None);
    }

    #[test]
    fn preview_includes_duplicates_within_one_source_and_across_sources() {
        let mut items = Records::default();
        items.adjust(7, 1);
        items.adjust(7, 1);
        items.adjust(1, 1);
        items.adjust(1, -1);
        items.adjust(2, 1);
        assert_eq!(items.total(), 3);
        assert_eq!(items.duplicates([1, 2, 2]), 2);
        assert_eq!(items.expand(), [2, 7, 7]);
        assert_eq!(items.count(1), 0);
        assert_eq!(items.count(7), 2);
    }

    #[test]
    fn one_record_per_report_for_many_page_hits() {
        let items = Records::from_reports([9, 8, 8, 9, 8]);
        assert_eq!(items.expand(), [8, 9]);
        assert_eq!(items.duplicates([]), 0);
    }
}

use std::collections::{BTreeMap, BTreeSet};

/// Select the next pending item in display order, excluding the current item.
pub(crate) fn next_open(pending: &[bool], current: Option<usize>) -> Option<usize> {
    let start = current
        .map_or(0, |i| i.saturating_add(1))
        .min(pending.len());
    (start..pending.len())
        .chain(0..start)
        .find(|&i| Some(i) != current && pending[i])
}

/// A search result starts with one record per report. A user may then record
/// repeated occurrences from an external search without cloning a work.
pub(crate) struct Records<T>(BTreeMap<T, usize>);

impl<T> Default for Records<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: Copy + Ord> Records<T> {
    pub(crate) fn from_reports(ids: impl IntoIterator<Item = T>) -> Self {
        Self(ids.into_iter().map(|id| (id, 1)).collect())
    }
    pub(crate) fn count(&self, id: T) -> usize {
        self.0.get(&id).copied().unwrap_or_default()
    }
    pub(crate) fn adjust(&mut self, id: T, amount: isize) {
        let n = self.count(id).saturating_add_signed(amount);
        if n == 0 {
            self.0.remove(&id);
        } else {
            self.0.insert(id, n);
        }
    }
    pub(crate) fn total(&self) -> usize {
        self.0.values().sum()
    }
    pub(crate) fn duplicates(&self, previous: impl IntoIterator<Item = T>) -> usize {
        let seen = previous.into_iter().collect::<BTreeSet<_>>();
        self.total() - self.0.keys().filter(|&id| !seen.contains(id)).count()
    }
    pub(crate) fn expand(&self) -> Vec<T> {
        self.0
            .iter()
            .flat_map(|(&id, &n)| std::iter::repeat_n(id, n))
            .collect()
    }
}
