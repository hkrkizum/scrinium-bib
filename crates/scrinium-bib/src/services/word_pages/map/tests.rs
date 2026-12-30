use super::*;

fn rendered(doc: &Document) -> Atlas {
    let layout = wordcraft_layout::layout(doc, &mut Default::default(), &Default::default());
    Atlas::from_layout(doc, &layout)
}

#[test]
fn align_accepts_plain_borrowed_text_and_rejects_reordered_anchors() {
    let atlas = Atlas {
        paragraphs: ["first", "last", "bibliography"].map(str::to_owned).into(),
        ..Default::default()
    };
    assert_eq!(atlas.align(&["first", "last"]), [Some(0), Some(1), None]);
    assert_eq!(atlas.align(&["last", "first"]), [None, None, None]);
}

#[test]
fn identical_citations_keep_their_positions_after_a_page_break() -> Result<(), &'static str> {
    let text = "\u{539f}\u{7a3f} (1)";
    let doc = Document::from_text(&format!("{text}\u{c}{text}\n{text}"));
    let map = rendered(&doc);
    assert!(map.valid());
    assert_eq!(map.pages.len(), 2);
    let line = format!("{text}\n{text}");
    assert_eq!(map.paragraphs, [line.clone(), text.to_owned()]);
    assert_eq!(map.align(&[line.as_str(), text]), [Some(0), Some(1)]);
    let first = map.pages[0].runs.first().ok_or("empty first page")?;
    assert_eq!((first.paragraph, first.start, first.end), (0, 0, 3));
    let second = map.pages[1].runs.first().ok_or("empty second page")?;
    assert_eq!((second.paragraph, second.start), (0, text.len() + 1));
    assert!(
        map.pages[1]
            .runs
            .iter()
            .any(|r| r.paragraph == 1 && r.start == 0)
    );
    Ok(())
}

#[test]
fn transfer_rejects_trailing_data_or_invalid_offsets() -> std::io::Result<()> {
    let mut map = rendered(&Document::from_text("a \u{539f}"));
    let mut bytes = map.encode()?;
    assert_eq!(Atlas::decode(&bytes)?, map);
    for n in 0..bytes.len() {
        assert!(Atlas::decode(&bytes[..n]).is_err());
    }
    bytes.push(0);
    assert!(Atlas::decode(&bytes).is_err());
    assert!(Atlas::decode(&[255; 80]).is_err());
    map.pages[0].runs[0].end = 3;
    assert!(!map.valid());
    Ok(())
}

#[test]
fn duplicate_text_after_an_insert_cannot_jump_to_a_different_reference() {
    let atlas = Atlas {
        paragraphs: ["before", "extra", "title", "title", "after"]
            .map(str::to_owned)
            .into(),
        ..Default::default()
    };
    let plain = ["before", "title", "after"];
    assert_eq!(atlas.align(&plain), [Some(0), None, None, None, Some(2)]);
}

#[test]
fn unavailable_japanese_families_use_local_japanese_faces_by_class() {
    let mut doc = Document::default();
    doc.settings.font_alt_names = vec![
        ("Yu Mincho".into(), "Publisher Serif".into()),
        (
            "\u{ff2d}\u{ff33} \u{660e}\u{671d}".into(),
            "MS Mincho".into(),
        ),
    ];
    let installed = |name: &str| {
        matches!(
            name,
            "Noto Serif CJK JP" | "Noto Sans CJK JP" | "Noto Sans CJK SC" | "Meiryo"
        )
    };
    super::fonts::supplement(&mut doc, installed);
    let alt = |family: &str| {
        doc.settings
            .font_alt_names
            .iter()
            .find(|(requested, _)| requested == family)
            .map(|(_, actual)| actual.as_str())
    };
    assert_eq!(alt("MS Mincho"), Some("Noto Serif CJK JP"));
    assert_eq!(
        alt("\u{ff2d}\u{ff33} \u{660e}\u{671d}"),
        Some("Noto Serif CJK JP")
    );
    assert_eq!(alt("Yu Gothic"), Some("Meiryo"));
    assert_eq!(alt("Meiryo"), None);
    assert_eq!(alt("Yu Mincho"), Some("Publisher Serif"));
    assert_eq!(alt("SimSun"), None);
    assert_eq!(doc.styles.default_chr.font_ea, None);
    let once = doc.settings.font_alt_names.clone();
    super::fonts::supplement(&mut doc, installed);
    assert_eq!(doc.settings.font_alt_names, once);
}

#[test]
fn japanese_language_default_does_not_replace_a_named_font_or_theme() {
    let installed = |name: &str| matches!(name, "Noto Sans CJK JP" | "Noto Sans CJK SC");
    let mut doc = Document::default();
    std::sync::Arc::make_mut(&mut doc.styles)
        .default_chr
        .lang_ea = Some("ja-JP".into());
    super::fonts::supplement(&mut doc, installed);
    assert_eq!(
        doc.styles.default_chr.font_ea.as_deref(),
        Some("Noto Sans CJK JP")
    );
    std::sync::Arc::make_mut(&mut doc.styles)
        .default_chr
        .font_ea = Some("Custom".into());
    super::fonts::supplement(&mut doc, installed);
    assert_eq!(doc.styles.default_chr.font_ea.as_deref(), Some("Custom"));
    let style = &mut std::sync::Arc::make_mut(&mut doc.styles).default_chr;
    style.font_ea = None;
    style.font_ea_theme = Some(wordcraft_doc::props::ThemeFont::MinorEastAsia);
    super::fonts::supplement(&mut doc, installed);
    assert_eq!(doc.styles.default_chr.font_ea, None);
}

fn roundtrip(doc: &Document) -> Result<(Document, DocLayout), Box<dyn std::error::Error>> {
    let mut doc = wordcraft_docx::read(&wordcraft_docx::write(doc)?)?;
    prepare(&mut doc);
    let options = wordcraft_pdf::PdfOptions::default().layout_options();
    let layout = wordcraft_layout::layout(&doc, &mut Default::default(), &options);
    Ok((doc, layout))
}

#[test]
fn japanese_table_cells_keep_separate_hit_targets_and_document_order()
-> Result<(), Box<dyn std::error::Error>> {
    use wordcraft_doc::{Block, Cell, Table};

    let mut doc = Document::from_text("before\nafter");
    let mut table = Table::new(1, 2, 320.);
    let title = "\u{8ad6}\u{6587} (1)";
    for cell in &mut table.rows[0].cells {
        cell.blocks = Cell::with_text(title).blocks;
    }
    doc.body.insert(1, Block::Table(table).into());
    let (doc, layout) = roundtrip(&doc)?;
    let atlas = Atlas::from_layout(&doc, &layout);
    assert_eq!(atlas.paragraphs, ["before", title, title, "after"]);
    let start = |paragraph| {
        atlas.pages[0]
            .runs
            .iter()
            .find(|r| r.paragraph == paragraph)
    };
    let left = start(1).ok_or("missing first cell")?;
    let right = start(2).ok_or("missing second cell")?;
    assert!(right.x - left.x > 150., "{left:?} {right:?}");
    assert!((left.y - right.y).abs() < 0.5);
    Ok(())
}

#[test]
fn column_breaks_move_text_horizontally_and_page_breaks_vertically()
-> Result<(), Box<dyn std::error::Error>> {
    let mut doc = Document::from_text("A\u{e}B\u{c}C");
    doc.last_section.columns.count = 2;
    doc.last_section.balance_columns = Some(false);
    let (doc, layout) = roundtrip(&doc)?;
    let atlas = Atlas::from_layout(&doc, &layout);
    assert_eq!(atlas.paragraphs, ["A\nB\nC"]);
    assert_eq!(atlas.pages.len(), 2);
    let [left, right] = atlas.pages[0].runs.as_slice() else {
        return Err("expected two columns on the first page".into());
    };
    assert!(right.x - left.x > 160.);
    assert_eq!((left.start, right.start), (0, 2));
    let next = atlas.pages[1].runs.first().ok_or("empty second page")?;
    assert_eq!(next.start, 4);
    assert!((next.x - left.x).abs() < 0.5);
    Ok(())
}

#[test]
fn artwork_equation_and_note_render_without_shifting_the_next_citation()
-> Result<(), Box<dyn std::error::Error>> {
    use wordcraft_doc::{Block, InlineObject, PartKind, Path};
    // Solid magenta PNG, 2x2 RGB.
    let mut doc = Document::from_text("Fig (1)");
    let media = doc.add_media(
        vec![
            137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 2, 0, 0, 0, 2,
            8, 2, 0, 0, 0, 253, 212, 154, 115, 0, 0, 0, 16, 73, 68, 65, 84, 120, 156, 99, 248, 207,
            240, 31, 136, 24, 32, 20, 0, 55, 214, 7, 249, 110, 210, 190, 125, 0, 0, 0, 0, 73, 69,
            78, 68, 174, 66, 96, 130,
        ],
        "png",
    );
    let note = wordcraft_doc::Paragraph::with_text("Footnote", Default::default());
    let id = doc.add_part(PartKind::Footnote, vec![Block::Para(note).into()]);
    let p = doc.para_mut(StoryRef::Body, &Path::top(0))?;
    for object in [
        InlineObject::NoteRef {
            id,
            kind: Default::default(),
            custom: String::new(),
        },
        InlineObject::Equation {
            linear: "x/y".into(),
            display: false,
            math: Default::default(),
        },
        InlineObject::Image {
            media,
            w: 24.,
            h: 24.,
            alt: String::new(),
            float: Default::default(),
            crop: [0.; 4],
            fx: Default::default(),
            ole: None,
        },
    ] {
        p.insert_object(3, object, &Default::default())?;
    }
    let (doc, layout) = roundtrip(&doc)?;
    let atlas = Atlas::from_layout(&doc, &layout);
    assert_eq!(atlas.paragraphs, ["Fig (1)"]);
    assert!(
        atlas.pages[0]
            .runs
            .iter()
            .any(|r| (r.start, r.end) == (4, 5))
    );
    let page = &layout.pages[0];
    assert!(page.items.iter().any(|i| matches!(
        i,
        Placed::Lines {
            story: StoryRef::Part(_),
            ..
        }
    )));
    assert!(
        page.items
            .iter()
            .any(|i| matches!(i, Placed::Lines { para, .. } if !para.maths.is_empty()))
    );
    let image = wordcraft_render::render_page(&doc, page, 1., &Default::default());
    assert!(
        image
            .pixels
            .as_chunks::<4>()
            .0
            .contains(&[255, 0, 255, 255])
    );
    Ok(())
}

#[test]
fn map_at_run_limit_is_complete_then_falls_back_to_the_body() -> std::io::Result<()> {
    // Reuse a shaped page to exercise the real limit without laying out
    // hundreds of thousands of glyphs in every test run.
    let line = "x".repeat(100);
    let doc = Document::from_text(&line);
    let mut layout = wordcraft_layout::layout(&doc, &mut Default::default(), &Default::default());
    let page = layout.pages[0].clone();
    layout.pages.resize(MAX_RUNS / line.len(), page);
    let plain = [line.as_str()];
    let atlas = Atlas::from_layout(&doc, &layout);
    assert!(atlas.valid());
    assert_eq!(atlas.align(&plain), [Some(0)]);
    assert_eq!(
        atlas.pages.iter().map(|p| p.runs.len()).sum::<usize>(),
        MAX_RUNS
    );
    assert_eq!(atlas.pages[layout.pages.len() - 1].runs[99].end, line.len());
    drop(atlas);

    let extra = wordcraft_layout::layout(
        &Document::from_text("x"),
        &mut Default::default(),
        &Default::default(),
    );
    layout.pages.extend(extra.pages);
    // Crossing the limit by one cluster disables hit testing for every
    // page. The map still travels to the UI and the full body is available.
    let fallback = Atlas::decode(&Atlas::from_layout(&doc, &layout).encode()?)?;
    assert_eq!(fallback.pages.len(), layout.pages.len());
    assert!(fallback.pages.iter().all(|p| p.runs.is_empty()));
    assert!(fallback.align(&plain).is_empty());
    assert_eq!(plain[0], line);
    Ok(())
}
