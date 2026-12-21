//! One viewport shifts both the header and the vertical list. Only the
//! horizontal input path changes its offset.
use gpui::{Pixels, ScrollHandle, point, px};

/// Allow native Shift-wheel events that have already been mapped to X.
fn horizontal_delta(x: f32, y: f32, shift: bool) -> Option<f32> {
    if x.abs() > y.abs() {
        Some(x)
    } else if shift && y != 0. {
        Some(y)
    } else {
        None
    }
}

pub(crate) struct Scrollbar {
    pub left: f32,
    pub width: f32,
    travel: f32,
    extent: f32,
}

impl Scrollbar {
    fn new(track: f32, extent: f32, offset: f32) -> Self {
        let width = if extent > 0. {
            (track * track / (track + extent)).max(28.).min(track)
        } else {
            track
        };
        let travel = track - width;
        let left = if extent > 0. {
            travel * (offset / extent).clamp(0., 1.)
        } else {
            0.
        };
        Self {
            left,
            width,
            travel,
            extent,
        }
    }

    fn grab(&self, pointer: f32) -> f32 {
        if (self.left..=self.left + self.width).contains(&pointer) {
            pointer - self.left
        } else {
            self.width / 2.
        }
    }

    fn offset(&self, pointer: f32, grab: f32) -> f32 {
        if self.travel <= 0. {
            return 0.;
        }
        ((pointer - grab) / self.travel).clamp(0., 1.) * self.extent
    }
}

#[derive(Default, Clone)]
pub(crate) struct Horizontal {
    pub handle: ScrollHandle,
    grab: Option<f32>,
}

impl Horizontal {
    /// Read GPUI's final dimensions after prepaint, including resize clamping.
    pub fn bar(&self) -> Scrollbar {
        Scrollbar::new(
            self.handle.bounds().size.width.into(),
            self.handle.max_offset().x.into(),
            (-self.handle.offset().x).into(),
        )
    }

    /// Consume horizontal gestures even at the edges, so the virtual list
    /// never interprets the remaining horizontal delta as vertical motion.
    pub fn scroll(&self, x: Pixels, y: Pixels, shift: bool) -> bool {
        let Some(dx) = horizontal_delta(x.into(), y.into(), shift) else {
            return false;
        };
        let offset = (self.handle.offset().x + px(dx)).clamp(-self.handle.max_offset().x, px(0.));
        self.handle.set_offset(point(offset, px(0.)));
        true
    }

    /// Start dragging the thumb or jump to a position on the track.
    pub fn press(&mut self, x: Pixels) {
        let pointer = (x - self.handle.bounds().origin.x).into();
        self.grab = Some(self.bar().grab(pointer));
        self.drag(x);
    }

    /// A drag may continue beyond the ends of the bar.
    pub fn drag(&self, x: Pixels) {
        if let Some(grab) = self.grab {
            let pointer = (x - self.handle.bounds().origin.x).into();
            let offset = self.bar().offset(pointer, grab);
            self.handle.set_offset(point(px(-offset), px(0.)));
        }
    }

    /// Whether the scrollbar is tracking a pointer.
    pub fn dragging(&self) -> bool {
        self.grab.is_some()
    }

    /// Finish a drag, keeping the last valid offset.
    pub fn release(&mut self) {
        self.grab = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normal_wheel_and_mostly_vertical_trackpad_do_not_pan_the_table() {
        assert_eq!(horizontal_delta(0., -32., false), None);
        assert_eq!(horizontal_delta(-0.5, 12., false), None);
        assert_eq!(horizontal_delta(0., 0., true), None);
        assert_eq!(horizontal_delta(-0.75, 0.1, false), Some(-0.75));
        assert_eq!(horizontal_delta(0., 32., true), Some(32.));
        assert_eq!(horizontal_delta(-32., 0., true), Some(-32.));
    }

    #[test]
    fn drag_keeps_the_grab_point_and_track_clicks_jump_to_the_pointer() {
        let bar = Scrollbar::new(400., 1200., 600.);
        assert_eq!((bar.left, bar.width), (150., 100.));
        let grab = bar.grab(225.);
        assert_eq!(bar.offset(225., grab), 600.);
        assert_eq!(bar.offset(250., grab), 700.);
        assert_eq!(bar.offset(-100., grab), 0.);
        assert_eq!(bar.offset(700., grab), 1200.);
        assert_eq!(bar.offset(350., bar.grab(350.)), 1200.);
        assert_eq!(bar.offset(50., bar.grab(50.)), 0.);
    }

    #[test]
    fn a_small_thumb_reaches_both_ends_and_a_fitting_table_cannot_scroll() {
        let bar = Scrollbar::new(200., 5200., 5200.);
        assert!(bar.width >= 24.);
        assert_eq!(bar.left + bar.width, 200.);
        assert_eq!(bar.offset(200., 0.), 5200.);
        for track in [0., 10., 560.] {
            let fitted = Scrollbar::new(track, 0., 0.);
            assert_eq!(fitted.left, 0.);
            assert_eq!(fitted.width, track);
            assert_eq!(fitted.offset(50., 20.), 0.);
        }
    }
}
