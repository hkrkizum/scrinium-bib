//! Continuous page coordinates in logical pixels, independent of GPUI.
use std::ops::Range;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Zoom {
    #[default]
    Width,
    Whole,
    Percent(u16),
}

impl Zoom {
    pub(crate) fn scale(self, viewport: [f32; 2], sheet: [f32; 2]) -> f32 {
        let horizontal = viewport[0] / sheet[0];
        match self {
            Self::Width => horizontal,
            Self::Whole => horizontal.min(viewport[1] / sheet[1]),
            Self::Percent(n) => f32::from(n) / 100.,
        }
        .max(0.001)
    }
}

pub(super) const PAD: f32 = 10.;
const GAP: f32 = 12.;

#[derive(Default, Debug, Clone, Copy)]
pub(crate) struct Cell {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

#[derive(Default)]
pub(crate) struct Strip {
    pub(crate) cells: Vec<Cell>,
    pub(crate) width: f32,
    pub(crate) height: f32,
}

impl Strip {
    pub(crate) fn new(sizes: &[[f32; 2]], view: [f32; 2], zoom: Zoom) -> Self {
        let available = view.map(|x| (x - 2. * PAD).max(1.));
        let mut width = available[0];
        let mut top = PAD;
        let mut cells = sizes
            .iter()
            .map(|&size| {
                let factor = zoom.scale(available, size);
                let cell = Cell {
                    left: 0.,
                    top,
                    width: size[0] * factor,
                    height: size[1] * factor,
                };
                width = width.max(cell.width);
                top += cell.height + GAP;
                cell
            })
            .collect::<Vec<_>>();
        for cell in &mut cells {
            cell.left = PAD + (width - cell.width) * 0.5;
        }
        Self {
            cells,
            width: width + 2. * PAD,
            height: top + PAD - GAP,
        }
    }

    pub(crate) fn visible(&self, y: f32, height: f32) -> Range<usize> {
        let start = self.cells.partition_point(|p| p.top + p.height <= y);
        let end = self.cells.partition_point(|p| p.top < y + height);
        start..end
    }

    pub(crate) fn current(&self, y: f32, height: f32) -> usize {
        // On two-page boundaries keep the page with most visible paper.
        let visible = self.visible(y, height);
        let mut most = 0.;
        let mut current = visible.start.min(self.cells.len().saturating_sub(1));
        for n in visible {
            let p = self.cells[n];
            let seen = (p.top + p.height).min(y + height) - p.top.max(y);
            if seen > most + 0.1 {
                current = n;
                most = seen;
            }
        }
        current
    }

    // Keep the page explicitly requested, even when the scroll view clamps
    // the last few pages to the same offset at a low zoom level.
    pub(crate) fn preferred(&self, y: f32, height: f32, pin: Option<(usize, f32)>) -> usize {
        if let Some((n, requested)) = pin
            && (y - requested.min((self.height - height).max(0.))).abs() < 1.
            && self.visible(y, height).contains(&n)
        {
            return n;
        }
        self.current(y, height)
    }

    pub(crate) fn position(&self, offset: f32) -> (usize, f32) {
        let n = self
            .cells
            .partition_point(|p| p.top + p.height <= offset + PAD);
        let Some(cell) = self.cells.get(n) else {
            return (n, 0.);
        };
        (n, ((offset + PAD - cell.top) / cell.height).clamp(0., 1.))
    }

    pub(crate) fn restore(&self, (n, fraction): (usize, f32)) -> f32 {
        self.cells
            .get(n)
            .or_else(|| self.cells.last())
            .map_or(0., |c| c.top - PAD + c.height * fraction)
    }
}

/// Decode visible pages before warming either neighbor. Keep the queue bounded.
pub(crate) fn priorities(current: usize, visible: Range<usize>, count: usize) -> Vec<usize> {
    if current >= count {
        return vec![];
    }
    let mut order = vec![current];
    order.extend(visible.clone().filter(|&n| n != current && n < count));
    if visible.end < count {
        order.push(visible.end);
    }
    if let Some(n) = visible.start.checked_sub(1) {
        order.push(n);
    }
    order
}

pub(crate) fn number(value: &str, count: usize) -> Option<usize> {
    value
        .trim()
        .parse::<usize>()
        .ok()?
        .checked_sub(1)
        .filter(|&index| index < count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_continuous_stack_selects_only_visible_pages_and_neighbors() {
        let sizes = [[800., 1000.]; 100];
        let strip = Strip::new(&sizes, [420., 750.], Zoom::Width);
        assert_eq!(strip.cells[0].height, 500.);
        assert_eq!(strip.cells[0].left, 10.);
        assert_eq!(strip.cells[1].top, 522.);
        assert_eq!(strip.visible(0., 750.), 0..2);
        assert_eq!(strip.current(510., 750.), 1);
        assert_eq!(strip.visible(514., 500.), 1..2);
        assert_eq!(strip.visible(51000., 750.), 99..100);
        assert_eq!(priorities(1, 1..3, 100), vec![1, 2, 3, 0]);
        assert_eq!(priorities(0, 0..1, 1), vec![0]);
        assert_eq!(priorities(99, 98..100, 100), vec![99, 98, 97]);
    }

    #[test]
    fn changing_viewport_or_zoom_keeps_same_page_and_in_page_position() {
        let sizes = [[800., 1000.], [1200., 600.], [800., 1000.]];
        let strip = Strip::new(&sizes, [420., 750.], Zoom::Width);
        assert_eq!(strip.cells[1].height, 200.);
        let pos = strip.position(562.);
        assert_eq!(pos.0, 1);
        let large = Strip::new(&sizes, [420., 750.], Zoom::Percent(100));
        assert_eq!(large.restore(pos), 1162.);
        assert_eq!(large.restore((300, 0.)), large.cells[2].top - 10.);
        assert_eq!(large.cells[0].left, 210.);
        assert_eq!(large.width, 1220.);
    }

    #[test]
    fn paged_movement_and_user_input_stay_within_document() {
        assert_eq!(number(" 10 ", 10), Some(9));
        for input in ["-1", "0", "11", "a", ""] {
            assert_eq!(number(input, 10), None);
        }
        assert_eq!(number("1", 0), None);
    }

    #[test]
    fn explicit_page_wins_when_multiple_sheets_fit_at_the_end() {
        let strip = Strip::new(&[[816., 1056.]; 4], [540., 900.], Zoom::Percent(25));
        let y = strip.height - 900.;
        assert_eq!(strip.current(y, 900.), 1);
        assert_eq!(
            strip.preferred(y, 900., Some((3, strip.restore((3, 0.))))),
            3
        );
        assert_eq!(
            strip.preferred(y, 900., Some((2, strip.restore((2, 0.))))),
            2
        );
        assert_eq!(
            strip.preferred(0., 900., Some((3, strip.restore((3, 0.))))),
            0
        );
        assert_eq!(priorities(11, 0..12, 12).len(), 12);
    }
}
