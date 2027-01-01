//! Retention of verified backup generations, independent of clock or storage.

/// Preserve the newest generation plus one per distinct day, ISO week and month.
/// Period identifiers must be supplied in descending chronological order.
pub fn retain_periods(periods: &[[(i32, u16); 3]], counts: [usize; 3]) -> Vec<bool> {
    let mut previous = [None; 3];
    let mut remaining = counts;
    let mut retained = Vec::with_capacity(periods.len());
    for &periods in periods {
        let mut keep = retained.is_empty();
        for (i, period) in periods.into_iter().enumerate() {
            if remaining[i] > 0 && previous[i] != Some(period) {
                remaining[i] -= 1;
                previous[i] = Some(period);
                keep = true;
            }
        }
        retained.push(keep);
    }
    retained
}
