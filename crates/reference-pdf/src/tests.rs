use super::*;

fn matches_text(text: &str, term: &str) -> bool {
    matched_text(text, term).is_some()
}

#[test]
fn search_respects_spaces_but_crosses_line_and_ligature_boundaries() {
    assert!(matches_text(
        "Scientific\n  o\u{fb03}ce",
        "SCIENTIFIC office"
    ));
    assert!(matches_text("long-\nterm results", "longterm"));
    assert!(matches_text("long-\nterm results", "long-term"));
    assert!(matches_text("\u{6587}\n\u{732e}", "\u{6587}\u{732e}"));
    assert!(!matches_text("a b", "ab"));
    assert!(!matches_text("a b", "  "));
}

#[test]
fn malformed_files_and_invalid_requests_return_errors() {
    assert!(matches!(
        Document::open(b"not a pdf".to_vec()),
        Err(Error::Damaged)
    ));
    assert!(matches!(Document::open(Vec::new()), Err(Error::Damaged)));
}

#[test]
fn standard_fonts_resolve_without_a_host_database() {
    use hayro::hayro_interpret::font::{FontQuery, StandardFont};
    assert!((settings().font_resolver)(&FontQuery::Standard(StandardFont::Helvetica)).is_some());
}

#[test]
fn selected_ranges_include_the_original_diacritics() {
    let source = "Cafe\u{301} \u{306f}\u{3099}";
    assert_eq!(matched_text(source, "CAF\u{c9}"), Some(0..6));
    assert_eq!(matched_text(source, "\u{3070}"), Some(7..13));
    assert_eq!(matched_text(source, "\u{306f}"), None);
}
