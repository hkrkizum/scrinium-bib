//! Presentation rules shared by the source picker and the screening queue.
use std::collections::{BTreeMap, BTreeSet};

/// Select the next pending item in display order, excluding the current item.
pub fn next_open(pending: &[bool], current: Option<usize>) -> Option<usize> {
    let start = current
        .map_or(0, |i| i.saturating_add(1))
        .min(pending.len());
    (start..pending.len())
        .chain(0..start)
        .find(|&i| Some(i) != current && pending[i])
}

/// A search result starts with one record per report. A user may then record
/// repeated occurrences from an external search without cloning a work.
pub struct Records<T>(BTreeMap<T, usize>);

impl<T> Default for Records<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: Copy + Ord> Records<T> {
    /// Start with one occurrence per distinct report, even for repeated page hits.
    pub fn from_reports(ids: impl IntoIterator<Item = T>) -> Self {
        Self(ids.into_iter().map(|id| (id, 1)).collect())
    }

    /// Return the number of selected occurrences, or zero if absent.
    pub fn count(&self, id: T) -> usize {
        self.0.get(&id).copied().unwrap_or_default()
    }

    /// Add or remove occurrences. Removing more than the current count clears the report.
    pub fn adjust(&mut self, id: T, amount: isize) {
        let n = self.count(id).saturating_add_signed(amount);
        if n == 0 {
            self.0.remove(&id);
        } else {
            self.0.insert(id, n);
        }
    }

    /// Count all occurrences selected for this source, including duplicates.
    pub fn total(&self) -> usize {
        self.0.values().sum()
    }

    /// Count repeated occurrences in this source and all occurrences seen in earlier sources.
    pub fn duplicates(&self, previous: impl IntoIterator<Item = T>) -> usize {
        let seen = previous.into_iter().collect::<BTreeSet<_>>();
        self.total() - self.0.keys().filter(|&id| !seen.contains(id)).count()
    }

    /// List the selected occurrences in report ID order for recording.
    pub fn expand(&self) -> Vec<T> {
        self.0
            .iter()
            .flat_map(|(&id, &n)| std::iter::repeat_n(id, n))
            .collect()
    }
}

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
    fn a_shortened_queue_resumes_at_the_first_pending_report() {
        let remaining = [false, true, true];
        assert_eq!(next_open(&remaining, Some(6)), Some(1));
        assert_eq!(next_open(&remaining, Some(usize::MAX)), Some(1));
        assert_eq!(next_open(&remaining, Some(1)), Some(2));
        assert_eq!(next_open(&[false, true, false], Some(1)), None);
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
    fn editing_the_source_count_keeps_duplicates_and_record_order_consistent() {
        let mut items = Records::from_reports([4, 8, 2]);
        items.adjust(4, -2);
        items.adjust(2, 1);
        items.adjust(8, 2);
        assert_eq!(items.expand(), [2, 2, 8, 8, 8]);
        assert_eq!(items.duplicates([4, 8]), 4);
        items.adjust(8, -3);
        assert_eq!(items.total(), 2);
        assert_eq!(items.duplicates([4, 8]), 1);
    }

    #[test]
    fn one_record_per_report_for_many_page_hits() {
        let items = Records::from_reports([9, 8, 8, 9, 8]);
        assert_eq!(items.expand(), [8, 9]);
        assert_eq!(items.duplicates([]), 0);
    }
}
