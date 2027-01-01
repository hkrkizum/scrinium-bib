use super::*;
use crate::MAX_CHARS;

fn horizontal(x: f64, y: f64) -> Position {
    Position::new(Affine::new([0.01, 0., 0., -0.01, x, y]), false, Some(500.))
}

fn text(layout: &Layout) -> String {
    layout.glyphs.iter().map(|g| g.0).collect()
}

#[test]
fn infer_boundaries_from_advances_including_column_return() -> Result<(), Error> {
    let mut layout = Layout::new((100, 100));
    for (s, x, y) in [
        ("f", 5., 10.),
        ("i", 9.9, 10.),
        ("x", 17.4, 10.),
        ("2", 22.4, 6.),
        ("a", 5., 22.),
        ("b", 60., 10.),
    ] {
        layout.push(s, horizontal(x, y))?;
    }
    assert_eq!(text(&layout), "fi x2\na\u{c}b");
    Ok(())
}

#[test]
fn explicit_padding_does_not_turn_a_line_into_columns() -> Result<(), Error> {
    let mut layout = Layout::new((150, 50));
    layout.push("A", horizontal(5., 15.))?;
    // Five ordinary spaces cover more than one em, as in a padded label.
    for x in [10., 15., 20., 25., 30.] {
        layout.push(" ", horizontal(x, 15.))?;
    }
    layout.push("B", horizontal(35., 15.))?;
    assert_eq!(text(&layout), "A B");
    assert_eq!(layout.glyphs[1].1, [30, 7, 35, 17]);
    // Spaces on both sides of a real gutter must not join the two columns.
    layout.push(" ", horizontal(40., 15.))?;
    layout.push(" ", horizontal(90., 15.))?;
    layout.push("C", horizontal(95., 15.))?;
    assert_eq!(text(&layout), "A B\u{c}C");
    assert_eq!(layout.glyphs[3].1, [0; 4]);
    Ok(())
}

#[test]
fn explicit_spaces_and_clipped_marks() -> Result<(), Error> {
    let mut layout = Layout::new((60, 50));
    for (s, x) in [("A", -2.), (" ", 3.), ("B", 8.), ("C", 80.)] {
        layout.push(s, horizontal(x, 6.))?;
    }
    assert_eq!(text(&layout), "A B");
    assert_eq!(layout.glyphs[0].1[..2], [0, 0]);
    assert!(layout.glyphs[1].1[0] < layout.glyphs[1].1[2]);
    Ok(())
}

#[test]
fn ligatures_can_be_selected_and_combining_marks_stay_attached() -> Result<(), Error> {
    let mut layout = Layout::new((100, 100));
    layout.push("ffi", horizontal(10., 20.))?;
    layout.push("a", horizontal(15., 20.))?;
    layout.push("\u{301}", horizontal(14., 14.))?;
    layout.push("b\u{5b0}", horizontal(20., 20.))?;
    layout.push("\u{301}", horizontal(150., 20.))?;
    assert_eq!(text(&layout), "ffia\u{301}b\u{5b0}");
    assert!(layout.glyphs[0].1[0] < layout.glyphs[2].1[0]);
    assert_eq!(layout.glyphs[3].1, layout.glyphs[4].1);
    assert_eq!(layout.glyphs[5].1, layout.glyphs[6].1);
    Ok(())
}

#[test]
fn vertical_and_rotated_baselines_follow_their_own_axis() -> Result<(), Error> {
    for (vertical, matrix) in [(true, [0.01, 0., 0., -0.01]), (false, [0., 0.01, 0.01, 0.])] {
        let [a, b, c, d] = matrix;
        let mut layout = Layout::new((100, 100));
        for (s, x, y) in [("A", 40., 10.), ("B", 40., 20.), ("C", 20., 10.)] {
            let transform = Affine::new([a, b, c, d, x, y]);
            layout.push(s, Position::new(transform, vertical, Some(1000.)))?;
        }
        assert_eq!(text(&layout), "AB\nC");
    }
    Ok(())
}

#[test]
fn inferred_separators_count_toward_the_worker_limit() -> Result<(), Error> {
    let mut layout = Layout::new((100, 100));
    layout
        .glyphs
        .resize(MAX_CHARS - 2, Glyph('a', [1, 1, 3, 4]));
    layout.push("x", horizontal(0., 40.))?;
    assert!(matches!(
        layout.push("b", horizontal(0., 60.)),
        Err(Error::TooLarge)
    ));
    assert!(layout.glyphs.len() <= MAX_CHARS);
    Ok(())
}

#[test]
fn overprinted_words_are_not_copied_twice_or_merged_at_low_zoom() -> Result<(), Error> {
    let mut layout = Layout::new((100, 100));
    for x in [10., 10., 10.2] {
        let start = layout.glyphs.len();
        layout.push("Copy", horizontal(x, 20.))?;
        layout.finish_run(start);
    }
    assert_eq!(text(&layout), "Copy");
    for x in [10., 10.5] {
        let start = layout.glyphs.len();
        let tiny = Affine::new([0.001, 0., 0., -0.001, x, 30.]);
        layout.push("o", Position::new(tiny, false, Some(500.)))?;
        layout.finish_run(start);
    }
    assert_eq!(text(&layout), "Copy\noo");
    Ok(())
}

#[test]
fn inferred_space_has_a_hit_target_but_the_column_gap_does_not() -> Result<(), Error> {
    let mut layout = Layout::new((100, 100));
    for (s, x) in [("a", 10.), ("b", 18.), ("c", 80.)] {
        layout.push(s, horizontal(x, 15.))?;
    }
    assert_eq!(text(&layout), "a b\u{c}c");
    assert_eq!(layout.glyphs[1], Glyph(' ', [15, 7, 18, 17]));
    assert_eq!(layout.glyphs[3], Glyph('\u{c}', [0; 4]));
    Ok(())
}

#[test]
fn type3_and_fill_stroke_text_follow_the_rotated_crop() -> Result<(), Error> {
    use hayro::hayro_syntax::Pdf;
    let stream = |s: &str| format!("<< /Length {} >>\nstream\n{s}\nendstream", s.len());
    let objects = [
        "<< /Type /Catalog /Pages 2 0 R >>".into(),
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>".into(),
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 120 100] /CropBox [10 10 110 90]
            /Rotate 90 /Resources << /Font << /F 5 0 R /G 6 0 R >> >> /Contents 4 0 R >>"
            .into(),
        stream("BT /F 10 Tf 20 60 Td 2 Tr (Bold) Tj /G 10 Tf 0 -20 Td 0 Tr [(A) -250 (A)] TJ ET"),
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>".into(),
        "<< /Type /Font /Subtype /Type3 /FontBBox [0 0 500 700] /FontMatrix [.001 0 0 .001 0 0]
            /Encoding << /Type /Encoding /Differences [65 /A] >> /FirstChar 65 /LastChar 65
            /Widths [500] /CharProcs << /A 7 0 R >> /Resources << >> >>"
            .into(),
        stream("500 0 d0 0 0 500 700 re f"),
    ];
    let doc = Pdf::new(crate::tests::pdf(&objects)).map_err(|_| Error::Damaged)?;
    let page = doc.pages().first().ok_or(Error::Damaged)?;
    let glyphs = extract(page, (80, 100))?;
    assert_eq!(glyphs.iter().map(|g| g.0).collect::<String>(), "Bold\nA A");
    let [left, top, right, bottom] = glyphs[5].1;
    assert!(left <= 33 && right > 33 && top <= 12 && bottom > 12);
    assert!(matches!(extract(page, (65_536, 100)), Err(Error::TooLarge)));
    Ok(())
}
