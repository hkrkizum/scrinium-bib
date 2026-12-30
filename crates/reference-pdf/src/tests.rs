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
fn search_prefers_the_first_occurrence_across_line_breaks() {
    let text = "refer-\nence and reference";
    assert_eq!(matched_text(text, "reference"), Some(0..11));
    assert_eq!(matched_text(text, "refer-ence"), Some(0..11));
    assert_eq!(matched_text("pre-\nprint", "print"), Some(5..10));
}

#[test]
fn soft_hyphens_preserve_the_text_range_across_wrapped_lines() {
    let term = "co\u{ad}\r\n  operate";
    assert_eq!(matched_text(term, "cooperate"), Some(0..term.len()));
    assert_eq!(matched_text("cooperate", term), Some(0..9));
    assert_eq!(matched_text("co\u{ad} operate", "cooperate"), None);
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
    assert!(
        (crate::fonts::settings().font_resolver)(&FontQuery::Standard(StandardFont::Helvetica))
            .is_some()
    );
}

#[test]
fn selected_ranges_include_the_original_diacritics() {
    let source = "Cafe\u{301} \u{306f}\u{3099}";
    assert_eq!(matched_text(source, "CAF\u{c9}"), Some(0..6));
    assert_eq!(matched_text(source, "\u{3070}"), Some(7..13));
    assert_eq!(matched_text(source, "\u{306f}"), None);
}

#[test]
fn halfwidth_kana_include_the_original_voicing_marks_in_copy_ranges() {
    for (raw, normalized) in [
        ("\u{ff76}\u{ff9e}", "\u{30ac}"),
        ("\u{ff8a}\u{ff9f}", "\u{30d1}"),
        ("\u{ff23}\u{ff33}\u{ff2c}", "csl"),
        ("\u{304b}\u{3099}", "\u{304c}"),
    ] {
        let source = format!("a{raw}b");
        let hit = matched_text(&source, normalized).and_then(|range| source.get(range));
        assert_eq!(hit, Some(raw));
        assert_eq!(matched_text(normalized, raw), Some(0..normalized.len()));
    }
    assert_eq!(matched_text("\u{ff76}\u{ff9e}", "\u{30ab}"), None);
    assert_eq!(
        matched_text("\u{ff76}\u{ff9e}\n\u{ff8a}\u{ff9f}", "\u{30ac}\u{30d1}"),
        Some(0..13)
    );
}

pub(super) fn pdf(objects: &[String]) -> Vec<u8> {
    let mut bytes = String::from("%PDF-1.7\n");
    let count = objects.len() + 1;
    let mut xref = format!("xref\n0 {count}\n0000000000 65535 f \n");
    for (i, object) in objects.iter().enumerate() {
        xref.push_str(&format!("{:010} 00000 n \n", bytes.len()));
        bytes.push_str(&format!("{} 0 obj\n{object}\nendobj\n", i + 1));
    }
    let offset = bytes.len();
    bytes.push_str(&format!(
        "{xref}trailer\n<< /Size {count} /Root 1 0 R >>\nstartxref\n{offset}\n%%EOF\n"
    ));
    bytes.into_bytes()
}

#[test]
fn substituted_condensed_letters_preserve_words_and_real_gaps() -> Result<(), Error> {
    let stream =
        "BT /F 12 Tf 12 56 Td [(WWW) -320 (W)] TJ /G 12 Tf 50 Tz 0 -24 Td [(WWW) -400 (W)] TJ ET";
    let doc = Document::open(pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 80] /Contents 4 0 R
            /Resources << /Font << /F 5 0 R /G 6 0 R >> >> >>".into(),
        format!("<< /Length {} >>\nstream\n{stream}\nendstream", stream.len()),
        "<< /Type /Font /Subtype /Type1 /BaseFont /FictitiousCondensed
            /Encoding /WinAnsiEncoding /FirstChar 87 /LastChar 87 /Widths [500]
            /FontDescriptor << /Type /FontDescriptor /FontName /FictitiousCondensed /Flags 32 >> >>".into(),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ]))?;
    let reader = doc.reader();
    let glyphs = reader.glyphs(0, (1200, 800))?;
    let text = glyphs.iter().map(|g| g.0).collect::<String>();
    assert_eq!(text, "WWW W\nWWW W");
    assert_eq!(reader.find("WWW W", 0)?, Some(0));
    let [left, _, right, _] = glyphs[0].1;
    assert!((55..=62).contains(&(right - left)));
    let [left, _, right, _] = glyphs[6].1;
    assert!((54..=59).contains(&(right - left)));
    Ok(())
}
