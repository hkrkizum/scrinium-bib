//! Geometry and short labels shared by both comparison columns.

#[derive(Clone, Copy)]
pub(super) struct Layout {
    pub(super) sidebar: f32,
    pub(super) side_by_side: bool,
}

impl Layout {
    pub(super) fn new(width: f32) -> Self {
        let sidebar = (width * 0.28).clamp(296., 360.);
        Self {
            sidebar,
            side_by_side: width - sidebar >= 2. * 340. + 36.,
        }
    }
}

// Reserve roughly two Latin glyphs per full-width character in narrow menus.
// Full titles are kept in tooltips and menu choices.
pub(in crate::ui::styles) fn short(text: &str, limit: usize) -> String {
    let mut width = 0;
    let mut prefix = 0;
    for (start, ch) in text.char_indices() {
        width += if ch.is_ascii() { 1 } else { 2 };
        if width > limit {
            return if limit == 0 {
                String::new()
            } else {
                format!("{}\u{2026}", &text[..prefix])
            };
        }
        if width < limit {
            prefix = start + ch.len_utf8();
        }
    }
    text.into()
}

// GPUI highlights cannot move the baseline. Use Unicode numeric scripts in
// the selectable preview; exported text and HTML use the original CSL runs.
pub(super) fn script(text: &str, raised: bool, lowered: bool) -> String {
    let digits = if raised {
        "\u{2070}\u{b9}\u{b2}\u{b3}\u{2074}\u{2075}\u{2076}\u{2077}\u{2078}\u{2079}"
    } else if lowered {
        "\u{2080}\u{2081}\u{2082}\u{2083}\u{2084}\u{2085}\u{2086}\u{2087}\u{2088}\u{2089}"
    } else {
        return text.into();
    };
    text.chars()
        .map(|c| {
            c.to_digit(10)
                .and_then(|index| digits.chars().nth(index as usize))
                .unwrap_or(c)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparison_stacks_until_both_styles_are_readable() {
        let compact = Layout::new(830.);
        assert!(compact.sidebar >= 282.);
        assert!(!compact.side_by_side);
        let wide = Layout::new(1240.);
        assert!(wide.side_by_side);
        assert!(wide.sidebar <= 360.);
        assert!(1240. - wide.sidebar >= 2. * 340.);
    }

    #[test]
    fn menu_labels_preserve_unicode_boundaries_and_keep_short_names() {
        assert_eq!(short("Harvard", 7), "Harvard");
        assert_eq!(
            short("A\u{8ad6}\u{6587}-extra", 6),
            "A\u{8ad6}\u{6587}\u{2026}"
        );
        assert_eq!(short("de-DE", 0), "");
    }

    #[test]
    fn numeric_scripts_retain_ranges_and_non_numeric_text() {
        assert_eq!(
            script("1\u{2013}23", true, false),
            "\u{b9}\u{2013}\u{b2}\u{b3}"
        );
        assert_eq!(script("H2O", false, true), "H\u{2082}O");
        assert_eq!(script("10.1/test", false, false), "10.1/test");
    }
}
