use super::*;
use reference_citation::Run;

#[test]
fn emphasis_uses_byte_offsets_in_the_displayed_text() {
    let first = Run {
        text: "12".into(),
        superscript: true,
        ..Run::default()
    };
    let second = Run {
        text: "\u{8a18}\u{9332}".into(),
        bold: true,
        italic: true,
        url: Some("https://example.org".into()),
        ..Run::default()
    };
    let tail = Run {
        text: ".".into(),
        ..Run::default()
    };
    let (text, spans) = preview::paragraph(&[first, Run::default(), second, tail]);
    assert_eq!(text, "\u{b9}\u{b2}\u{8a18}\u{9332}.");
    assert_eq!(spans.len(), 1);
    let Some((range, style)) = spans.first() else {
        return;
    };
    assert_eq!(text.get(range.clone()), Some("\u{8a18}\u{9332}"));
    assert_eq!(style.font_weight, Some(FontWeight::BOLD));
    assert_eq!(style.font_style, Some(gpui::FontStyle::Italic));
    assert!(style.color.is_some() && style.underline.is_some());
}

#[test]
fn preview_limits_are_explicit_but_leave_the_output_untouched() {
    assert!(preview::notice(1).is_none());
    assert!(preview::notice(preview::LIMIT).is_none());
    let notice = preview::notice(1000).unwrap_or_default();
    assert!(notice.contains(&preview::LIMIT.to_string()));
    assert!(notice.contains("1000"));
    assert!((1..=100).contains(&preview::LIMIT));
}

#[test]
fn unrecognized_and_missing_styles_do_not_impersonate_a_known_format() {
    assert_eq!(catalog::format_name(None), label("style-unknown"));
    assert_eq!(catalog::format_name(Some("future")), "future");
    assert_eq!(catalog::format_name(Some("numeric")), label("style-number"));
    assert_eq!(
        catalog::format_name(Some("author-date")),
        label("style-author-date")
    );
}

#[test]
fn selection_stays_read_only_during_rendering_or_review() {
    assert!(!controls::selection_locked(false, false));
    assert!(controls::selection_locked(true, false));
    assert!(controls::selection_locked(false, true));
    assert!(controls::selection_locked(true, true));
    assert_ne!(label("style-reload"), "style-reload");
}

#[test]
fn review_keeps_all_changes_visible_without_reopening_other_sidebar_sections() {
    let mut panels = super::super::contract::Sidebar::default();
    assert!(panels.show_filters(false));
    assert!(panels.show_catalog(false));
    panels.catalog.toggle();
    assert!(panels.show_filters(false));
    assert!(!panels.show_catalog(false));
    assert!(!panels.show_filters(true));
    assert!(panels.show_catalog(true));
    assert!(!panels.show_catalog(false));
    panels.filters.toggle();
    assert!(!panels.show_filters(false));
    assert!(panels.order.is_open());
}
