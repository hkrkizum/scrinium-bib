//! The reflowable reader approximates a single scrolling manuscript.

/// At 96 dpi, a letter-size sheet is 816 pixels wide. Allow the sheet to
/// narrow and the text to wrap when sharing a display with the editor.
#[derive(Clone, Copy)]
pub(super) struct Paper {
    pub(super) width: f32,
    pub(super) font: f32,
    pub(super) line: f32,
    pub(super) after: f32,
    pub(super) inset: f32,
}

impl Paper {
    pub(super) fn at(percent: u16) -> Self {
        let scale = f32::from(percent) / 100.;
        Self {
            width: 816. * scale,
            font: 15. * scale,
            line: 21. * scale,
            after: 9. * scale,
            inset: (34. * scale).min(48.),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manuscript_measure_and_text_scale_together() {
        let base = Paper::at(100);
        assert_eq!(base.width, 816.);
        assert_eq!(base.line + base.after, 30.);
        assert!(base.line > base.font);
        for (pct, factor) in [(50, 0.5), (125, 1.25), (200, 2.), (300, 3.)] {
            let larger = Paper::at(pct);
            assert_eq!(larger.width, base.width * factor);
            assert_eq!(larger.font, base.font * factor);
            assert_eq!(larger.line, base.line * factor);
            assert_eq!(larger.after, base.after * factor);
        }
    }

    #[test]
    fn zoom_keeps_vertical_margins_small_on_short_windows() {
        assert_eq!(Paper::at(100).inset, 34.);
        assert!(Paper::at(300).inset <= 48.);
        assert!(Paper::at(50).inset > 0.);
    }
}
