//! Decide which verified generations to retain, using UTC calendar periods.

use time::OffsetDateTime;

/// Candidates must be verified and sorted newest first. One generation can
/// cover several periods. Never prune the newest snapshot.
pub(crate) fn keep(times: &[i64], counts: [usize; 3]) -> Vec<bool> {
    let mut previous = [None; 3];
    let mut remaining = counts;
    let mut retained = Vec::with_capacity(times.len());
    for &timestamp in times {
        let Ok(date) = OffsetDateTime::from_unix_timestamp(timestamp) else {
            return vec![true; times.len()];
        };
        let (week_year, week, _) = date.to_iso_week_date();
        let periods = [
            (date.year(), date.ordinal()),
            (week_year, u16::from(week)),
            (date.year(), date.month() as u16),
        ];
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retain_the_newest_per_day_iso_week_and_month_even_across_new_year() {
        // Monday 2024-01-01 UTC. The latest date, 2025-01-01, falls in
        // the same ISO week as Monday 2024-12-30.
        let base = 1_704_067_200;
        let days = [366, 365, 364, 363, 362, 330, 329, 300, 100];
        let times = days.map(|day| base + day * 86_400_i64);
        assert_eq!(
            keep(&times, [1, 2, 3]),
            [true, true, false, true, false, true, false, false, false]
        );
        assert_eq!(
            keep(&times, [2, 0, 0]),
            [true, true, false, false, false, false, false, false, false]
        );
    }

    #[test]
    fn same_day_snapshots_rotate_and_an_invalid_clock_never_authorizes_deletion() {
        assert_eq!(
            keep(&[10, 9, 8, 7], [7, 4, 12]),
            [true, false, false, false]
        );
        assert_eq!(keep(&[i64::MAX, 1], [1, 0, 0]), [true, true]);
    }
}
