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

/// Count every current PDF association, including unavailable files. A missing
/// digest can never establish coverage, even when a previous digest is empty.
pub fn unprotected(total: u64, hashes: &[String], sizes: &[u64], full: &[String]) -> (u64, u64) {
    let covered: std::collections::HashSet<_> = full.iter().filter(|s| !s.is_empty()).collect();
    let mut count = total;
    let mut bytes = 0u64;
    for (hash, &size) in hashes.iter().zip(sizes) {
        if covered.contains(hash) {
            count = count.saturating_sub(1);
        } else {
            bytes = bytes.saturating_add(size);
        }
    }
    (count, bytes)
}

/// Independent limits for suggesting a new full backup.
pub struct Limits {
    /// Number of unprotected files.
    pub count: u64,
    /// Unprotected size in MiB.
    pub megabytes: u64,
    /// Elapsed UTC days since the last complete snapshot.
    pub days: u64,
}

impl Limits {
    /// Missing or incomplete backups cannot suppress a reminder.
    pub fn due(&self, last: Option<i64>, now: i64, count: u64, bytes: u64) -> bool {
        count >= self.count
            || bytes >= self.megabytes.saturating_mul(1_048_576)
            || last.is_none_or(|t| now >= t && now.abs_diff(t) >= self.days.saturating_mul(86400))
    }
}
