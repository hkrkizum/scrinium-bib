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

#[test]
fn evidence_quote_on_page_five_follows_original_glyphs_after_reopen() -> Result<(), Error> {
    let bytes = evidence_pdf();
    let doc = Document::open(bytes.clone())?;
    let reader = doc.reader();
    assert_eq!(reader.count(), 5);
    let page = reader.find("120 PARTICIPANTS", 0)?.ok_or(Error::Damaged)?;
    assert_eq!(page + 1, 5);
    let size = (480, 320);
    let glyphs = reader.glyphs(page, size)?;
    let text = glyphs.iter().map(|g| g.0).collect::<String>();
    let hits = [
        ("\u{65e5}\u{672c}", "\u{65e5}\n\u{672c}", 0..7),
        ("120 PARTICIPANTS", "120 participants", 8..24),
    ];
    let reopened = Document::open(bytes)?;
    let mut zoomed = reopened.reader();
    let scaled = zoomed.glyphs(page, (960, 640))?;
    let bitmap = zoomed.render(page, (960, 640), [0, 0, 960, 640])?;
    assert!(scaled.iter().map(|g| g.0).eq(text.chars()));
    for (term, quote, bytes) in hits {
        assert_eq!(reader.find(term, 1)?, Some(page));
        let hit = matched_text(&text, term).ok_or(Error::Damaged)?;
        assert_eq!(hit, bytes);
        assert_eq!(text.get(hit.clone()), Some(quote));
        // Match the viewer's byte-to-scalar conversion before indexing glyphs.
        let start = text[..hit.start].chars().count();
        let cells = start..start + text[hit].chars().count();
        let selected = scaled.get(cells.clone()).ok_or(Error::Damaged)?;
        assert_eq!(selected.iter().map(|g| g.0).collect::<String>(), quote);
        for (&Glyph(ch, rect), original) in selected.iter().zip(&glyphs[cells]) {
            for (new, old) in rect.into_iter().zip(original.1) {
                assert!(new.abs_diff(old * 2) <= 1);
            }
            if ch.is_whitespace() {
                continue;
            }
            let [x0, y0, x1, y1] = rect;
            assert!(x0 < x1 && y0 < y1 && x1 <= 960 && y1 <= 640);
            assert!((y0..y1).any(|y| {
                (x0..x1).any(|x| bitmap[(usize::from(y) * 960 + usize::from(x)) * 4] < 128)
            }));
        }
    }
    Ok(())
}

#[test]
fn evidence_image_only_page_has_ink_but_no_searchable_text() -> Result<(), Error> {
    let doc = Document::open(evidence_pdf())?;
    let mut reader = doc.reader();
    let pixels = reader.render(0, (240, 160), [0, 0, 240, 160])?;
    assert!(pixels.contains(&0));
    assert!(reader.glyphs(0, (240, 160))?.is_empty());
    assert!(!reader.page_matches("120", 0)?);
    assert!(reader.page_matches("120", 1)?);
    assert!(reader.page_matches("participants", 2)?);
    assert_eq!(reader.find("moderate intensity", 0)?, Some(3));
    Ok(())
}

// Type 3 outlines and ToUnicode mappings avoid dependencies on Japanese system fonts.
// Pages two and three are a deliberate trap for whole-document concatenation.
fn evidence_pdf() -> Vec<u8> {
    let stream = |s: &str| format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len());
    let page = |content| format!("<< /Type /Page /Parent 2 0 R /Contents {content} 0 R >>");
    pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R 4 0 R 5 0 R 6 0 R 7 0 R] /Count 5
            /MediaBox [0 0 240 160] /Resources << /Font << /F 8 0 R /J 9 0 R >>
            /XObject << /Scan 10 0 R >> >> >>"
            .into(),
        page(11),
        page(12),
        page(13),
        page(14),
        page(15),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 1000 1000]
            /FontMatrix [.001 0 0 .001 0 0] /Encoding << /Type /Encoding /Differences [65 /A /B] >>
            /FirstChar 65 /LastChar 66 /Widths [1000 1000] /CharProcs << /A 16 0 R /B 17 0 R >>
            /Resources << >> /ToUnicode 18 0 R >>"
            .into(),
        "<< /Type /XObject /Subtype /Image /Width 1 /Height 1 /ColorSpace /DeviceGray
            /BitsPerComponent 8 /Length 3 /Filter /ASCIIHexDecode >>\nstream\n00>\nendstream"
            .into(),
        stream("q 200 0 0 120 20 20 cm /Scan Do Q"),
        stream("BT /F 14 Tf 20 80 Td (120) Tj ET"),
        stream("BT /F 14 Tf 20 80 Td (participants) Tj ET"),
        stream("BT /F 14 Tf 20 80 Td (mod-) Tj 0 -20 Td (erate intensity) Tj ET"),
        stream(
            "BT /J 16 Tf 20 120 Td (A) Tj 0 -24 Td (B) Tj /F 14 Tf 0 -24 Td (120 participants) Tj ET",
        ),
        stream("1000 0 d0 70 w 180 50 640 680 re 180 390 m 820 390 l S"),
        stream(
            "1000 0 d0 70 w 500 790 m 500 0 l 50 630 m 950 630 l 90 110 m 500 630 l 910 110 l 240 210 m 760 210 l S",
        ),
        stream(
            "/CIDInit /ProcSet findresource begin 12 dict begin begincmap
            /CMapName /Probe def /CMapType 2 def
            1 begincodespacerange <00> <FF> endcodespacerange
            2 beginbfchar <41> <65E5> <42> <672C> endbfchar
            endcmap CMapName currentdict /CMap defineresource pop end end",
        ),
    ])
}

#[test]
fn index_does_not_match_across_columns_and_selection_survives_zoom() -> Result<(), Error> {
    let stream = "BT /F 11 Tf 30 710 Td (far left) Tj 320 0 Td (right side) Tj ET";
    let doc = Document::open(pdf(&[
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R
            /Resources << /Font << /F 5 0 R >> >> >>"
            .into(),
        format!(
            "<< /Length {} >>\nstream\n{stream}\nendstream",
            stream.len()
        ),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
    ]))?;
    let reader = doc.reader();
    assert!(!reader.page_matches("left right", 0)?);
    assert!(reader.page_matches("right side", 0)?);
    for size in [(100, 129), (612, 792), (2345, 3035)] {
        let glyphs = reader.glyphs(0, size)?;
        let text = glyphs.iter().map(|glyph| glyph.0).collect::<String>();
        assert_eq!(text, "far left\u{c}right side");
        assert_eq!(text, reader.page_text(0)?);
        assert_eq!(matched_text(&text, "right side"), Some(9..19));
        assert_eq!(glyphs[8].1, [0; 4]);
    }
    Ok(())
}

#[test]
fn column_boundaries_block_hyphen_and_cjk_joining() {
    assert!(!matches_text("mod-\n\u{c}erate", "moderate"));
    assert!(!matches_text("\u{65e5}\n\u{c}\u{672c}", "\u{65e5}\u{672c}"));
    assert_eq!(matched_text("a\u{c}o\u{fb03}ce", "office"), Some(2..8));
}
