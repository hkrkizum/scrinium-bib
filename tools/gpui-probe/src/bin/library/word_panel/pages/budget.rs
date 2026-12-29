//! Bound decoded BGRA memory including all half-size levels.
const BUDGET: usize = 48 * 1024 * 1024;

pub(crate) fn plan(
    sizes: &[[f32; 2]],
    order: &[usize],
    visible: std::ops::Range<usize>,
    sharp: bool,
) -> Vec<(usize, bool)> {
    let mut remaining = BUDGET;
    let mut keep = Vec::new();
    for &n in order {
        let Some([w, h]) = sizes.get(n).copied() else {
            continue;
        };
        // The worker caps the long side at 3072 pixels, even for posters.
        let compact = !keep.is_empty() || !sharp || !visible.contains(&n);
        let scale = f32::min(if compact { 1.125 } else { 2.25 }, 3071. / w.max(h));
        let bytes = ((w * scale).ceil() as usize + 1) * ((h * scale).ceil() as usize + 1) * 16 / 3;
        if bytes <= remaining || keep.is_empty() {
            remaining = remaining.saturating_sub(bytes);
            keep.push((n, compact));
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
        assert_eq!(compact, [(12, true), (13, true), (14, true), (11, true)]);
        let large = plan(&sizes, &order, 12..14, true);
        assert_eq!(large[0], (12, false));
        assert_eq!(large[1], (13, true));
        assert_eq!(
            plan(&[[4000., 4000.]; 2], &[0, 1], 0..1, true),
            [(0, false)]
        );
    }
}
