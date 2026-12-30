//! Bound decoded BGRA memory including all half-size levels.
const BUDGET: usize = 48 * 1024 * 1024;

pub(crate) fn plan(
    sizes: &[[f32; 2]],
    order: &[usize],
    visible: std::ops::Range<usize>,
    sharp: bool,
) -> Vec<(usize, bool, u16)> {
    let estimate = |n: usize, compact: bool, cap: u16| {
        let [w, h] = sizes[n];
        let scale = f32::min(
            if compact { 1.125 } else { 2.25 },
            (f32::from(cap) - 1.) / w.max(h),
        );
        ((w * scale).ceil() as usize + 1) * ((h * scale).ceil() as usize + 1) * 16 / 3
    };
    let visible_cost = order
        .iter()
        .enumerate()
        .filter(|(_, n)| visible.contains(n))
        .map(|(i, &n)| estimate(n, i != 0 || !sharp, 3072))
        .sum::<usize>();
    // When a group of posters would overflow the budget, give every visible
    // sheet a share first. A blocked prefetch must never leave a loading tile.
    let cap = if visible_cost > BUDGET {
        (((BUDGET * 3 / 16 / visible.len().max(1)) as f64).sqrt() as u16)
            .saturating_sub(2)
            .clamp(8, 3072)
    } else {
        3072
    };
    let mut remaining = BUDGET;
    let mut keep = Vec::new();
    for &n in order {
        let compact = !keep.is_empty() || !sharp || !visible.contains(&n);
        // Prefetch a small placeholder. The cache promotes it to the full
        // visible resolution on entry, independently of the zoom level.
        let limit = if visible.contains(&n) { cap } else { 896 };
        let bytes = estimate(n, compact, limit);
        if bytes <= remaining {
            remaining -= bytes;
            keep.push((n, compact, limit));
        }
    }
    keep
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keep_the_active_sheet_and_prefer_visible_paper_before_neighbors() {
        let sizes = [[816., 1056.]; 100];
        let order = vec![12, 13, 14, 11];
        let compact = plan(&sizes, &order, 12..14, false);
        assert_eq!(
            compact,
            [
                (12, true, 3072),
                (13, true, 3072),
                (14, true, 896),
                (11, true, 896)
            ]
        );
        let large = plan(&sizes, &order, 12..14, true);
        assert_eq!(large[0], (12, false, 3072));
        assert_eq!(large[1], (13, true, 3072));
        assert_eq!(
            plan(&[[4000., 4000.]; 2], &[0, 1], 0..1, true),
            [(0, false, 3072)]
        );
    }

    #[test]
    fn all_visible_posters_get_a_bounded_preview() {
        let inc = plan(&[[4000., 4000.]; 4], &[2, 1, 3, 0], 1..3, true);
        assert_eq!(inc.len(), 2);
        assert!(inc.iter().all(|entry| entry.2 <= 2172));
        let many = plan(
            &[[816., 1056.]; 12],
            &(0..12).collect::<Vec<_>>(),
            0..12,
            false,
        );
        assert_eq!(many.len(), 12);
        assert!(many.iter().all(|entry| entry.2 < 900));
    }
}
