//! A project selects exactly one citation syntax.
use super::*;
use reference_word_docx::{
    Rendered, Run,
    draft::{MAX_GROUP, MAX_MARKER_BYTES},
};

#[test]
fn standard_leaves_pandoc_like_comments_untouched_in_preview_and_submission() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.docx");
    let target = dir.path().join("out.docx");
    let text = "[@somthing-comment] [[cite:Alias-A]] [@B] [@unclosed";
    draft(&path, &paragraph(text), &[])?;
    let (preview, lines) = Draft::preview(&path)?;
    assert_eq!(lines[0].text, text);
    assert_eq!(preview.sites().len(), 1);
    assert_eq!(preview.sites()[0].text, "[[cite:Alias-A]]");
    assert!(lines[0].issues.is_empty());
    assert_eq!(Draft::open(&path)?.sites(), preview.sites());
    preview
        .bind(&binding::library()?)?
        .submission_rendered_copy(
            &target,
            &Rendered {
                citations: vec![vec![Run {
                    text: "(1)".into(),
                    ..Run::default()
                }]],
                bibliography: vec![],
            },
        )?;
    assert_eq!(
        Draft::preview(&target)?.1[0].text,
        "[@somthing-comment] (1) [@B] [@unclosed"
    );
    Ok(())
}

fn custom(open: &str, close: &str) -> Syntax {
    Syntax::Custom {
        open: open.into(),
        close: close.into(),
    }
}

#[test]
fn formatted_groups_and_pages_round_trip_in_only_the_selected_syntax() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.docx");
    assert_eq!(Syntax::default(), Syntax::Standard);
    for (syntax, group, single) in [
        (
            Syntax::Standard,
            "[[cite:Alias-A; B]]",
            "[[cite:B, pp. 45-47]]",
        ),
        (Syntax::Pandoc, "[@Alias-A; @B]", "[@B, pp. 45-47]"),
        (custom("{{", "}}"), "{{Alias-A; B}}", "{{B, pp. 45-47}}"),
        (
            custom("{{ref:", "}}"),
            "{{ref:Alias-A; B}}",
            "{{ref:B, pp. 45-47}}",
        ),
        (
            custom("\u{3010}", "\u{3011}"),
            "\u{3010}Alias-A; B\u{3011}",
            "\u{3010}B, pp. 45-47\u{3011}",
        ),
    ] {
        assert!(syntax.valid());
        assert_eq!(
            serde_json::from_str::<Syntax>(&serde_json::to_string(&syntax)?)?,
            syntax
        );
        assert_eq!(syntax.format(&["Alias-A".into(), "B".into()], None)?, group);
        assert_eq!(syntax.format(&["B".into()], Some("pp. 45-47"))?, single);
        let text = format!("before {group}{single} after");
        draft(&path, &paragraph(&text), &[])?;
        let (preview, lines) = Draft::preview_with(&path, &syntax)?;
        assert_eq!(preview.sites().len(), 2);
        assert_eq!(preview.sites()[0].keys, ["Alias-A", "B"]);
        assert_eq!(preview.sites()[1].page.as_deref(), Some("45-47"));
        assert_eq!(&text[lines[0].sites[1].0.clone()], single);
        assert_eq!(Draft::open_with(&path, &syntax)?.sites(), preview.sites());
        if syntax != Syntax::Standard {
            assert!(Draft::open(&path)?.sites().is_empty());
        }
    }
    assert_eq!(
        Syntax::Standard.format(&["B".into()], Some("p. 45"))?,
        "[[cite:B, p. 45]]"
    );
    Ok(())
}

#[test]
fn rejects_ambiguous_or_oversize_delimiters_and_invalid_marker_payloads() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.docx");
    draft(&path, &paragraph("prose"), &[])?;
    for (open, close) in [
        ("", "}"),
        ("{", ""),
        ("(", "("),
        ("{{", "{"),
        ("{", "}{"),
        ("A", "Z"),
        ("-", ">"),
        ("<", ">"),
        ("<", ">>"),
        ("{{", "."),
        ("{{", "_"),
        ("{{", ","),
        ("{;", "}"),
        ("{ @", "}"),
        ("{ \n", "}"),
        ("{ref:", "\u{200b}"),
        ("{{", "}\u{202e}"),
        ("{{", "}}}}}}}}}}}}}}}}}"),
    ] {
        let syntax = custom(open, close);
        assert!(!syntax.valid(), "{syntax:?}");
        assert!(syntax.format(&["A".into()], None).is_err());
        assert!(Draft::preview_with(&path, &syntax).is_err());
        assert!(Draft::open_with(&path, &syntax).is_err());
    }
    for syntax in [Syntax::Standard, Syntax::Pandoc, custom("{{", "}}")] {
        for keys in [
            vec![],
            vec!["".into()],
            vec!["A; B".into()],
            vec!["A".into(), "A".into()],
            vec!["A, p. 1".into()],
            vec!["fig-data".into()],
            vec!["a".repeat(MAX_MARKER_BYTES)],
            (0..=MAX_GROUP).map(|n| n.to_string()).collect(),
        ] {
            assert!(syntax.format(&keys, None).is_err());
        }
        for locator in ["", "pp. 9-3", "p. 0", "p. 3\n", "p. 1]]", "p. 1; B"] {
            assert!(syntax.format(&["A".into()], Some(locator)).is_err());
        }
        assert!(
            syntax
                .format(&["A".into(), "B".into()], Some("p. 1"))
                .is_err()
        );
    }
    Ok(())
}

#[test]
fn incomplete_closers_recover_at_the_next_exact_opener_and_block_output() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.docx");
    for (syntax, invalid, valid) in [
        (Syntax::Standard, "[[cite:B]", "[[cite:Alias-A]]"),
        (Syntax::Standard, "[[cite:@A]]", "[[cite:Alias-A]]"),
        (Syntax::Standard, "[[cite:B; B]]", "[[cite:Alias-A]]"),
        (Syntax::Pandoc, "[@B; Alias-A]", "[@Alias-A]"),
        (custom("{{", "}}"), "{{B}", "{{Alias-A}}"),
        (
            custom("\u{300c}", "\u{300d}"),
            "\u{300c}B",
            "\u{300c}Alias-A\u{300d}",
        ),
    ] {
        draft(&path, &paragraph(&format!("{invalid}{valid}")), &[])?;
        let (preview, lines) = Draft::preview_with(&path, &syntax)?;
        assert_eq!(lines[0].issues.len(), 1);
        assert_eq!(lines[0].issues[0], 0..invalid.len());
        assert_eq!(preview.sites().len(), 1);
        assert_eq!(preview.sites()[0].text, valid);
        assert!(preview.bind(&binding::library()?).is_err());
        assert!(Draft::open_with(&path, &syntax).is_err());
    }
    Ok(())
}

#[test]
fn xml_escaped_custom_markers_cross_runs_but_never_hidden_text() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("input.docx");
    let syntax = custom("<<", ">>");
    draft(
        &path,
        &paragraph("&lt;</w:t><w:t>&lt;A&gt;B&gt;</w:t><w:t>&gt;"),
        &[],
    )?;
    assert_eq!(Draft::open_with(&path, &syntax)?.sites()[0].keys, ["A>B"]);
    for (syntax, start, end) in [
        (Syntax::Standard, "[[c", "ite:A]]"),
        (Syntax::Pandoc, "[", "@A]"),
        (custom("{{", "}}"), "{", "{A}}"),
    ] {
        let body = format!("{start}</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>{end}");
        draft(&path, &paragraph(&body), &[])?;
        assert!(Draft::preview_with(&path, &syntax).is_err());
        assert!(Draft::open_with(&path, &syntax).is_err());
    }
    Ok(())
}

#[test]
fn removing_hidden_text_cannot_create_a_marker_in_the_published_body() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("hidden.docx");
    for (syntax, before, after) in [
        (Syntax::Standard, "[[cite:Alias-A]] [[ci", "te:B]]"),
        (Syntax::Pandoc, "[@Alias-A] [", "@B]"),
        (custom("{{ref:", "}}"), "{{ref:Alias-A}} {", "{ref:B}}"),
    ] {
        let body = format!(
            "<w:p><w:r><w:t>{before}</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>private</w:t></w:r><w:r><w:t>{after}</w:t></w:r></w:p>"
        );
        draft(&path, &body, &[])?;
        assert!(Draft::open_with(&path, &syntax).is_err());
        assert!(Draft::preview_with(&path, &syntax).is_err());
    }
    Ok(())
}

#[test]
fn removing_hidden_text_cannot_create_a_marker_in_a_header() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("hidden.docx");
    let header = format!(
        r#"<w:hdr xmlns:w="{W}"><w:p><w:r><w:t>[[ci</w:t></w:r><w:r><w:rPr><w:vanish/></w:rPr><w:t>private</w:t></w:r><w:r><w:t>te:B]]</w:t></w:r></w:p></w:hdr>"#
    );
    draft(
        &path,
        &paragraph("[[cite:Alias-A]]"),
        &[("word/header1.xml", &header)],
    )?;
    assert!(Draft::open(&path).is_err());
    assert!(Draft::preview(&path).is_err());
    assert!(Draft::preview_with(&path, &Syntax::Pandoc).is_ok());
    Ok(())
}

#[test]
fn per_work_pages_survive_the_entire_group_in_frozen_copies() -> Test {
    use reference_citation::catalog::Catalog;
    use reference_word_docx::review::{Issue, Review};
    use std::collections::HashMap;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("group.docx");
    let data = binding::library()?;
    let catalog = Catalog::open(dir.path().join("styles"))?;
    let apa = catalog.resolve("http://www.zotero.org/styles/apa")?;
    let nlm = catalog.resolve(binding::NLM)?;
    for (index, (syntax, marker)) in [
        (Syntax::Standard, "[[cite:Alias-A, p. 123; B, pp. 456-459]]"),
        (Syntax::Pandoc, "[@Alias-A, p. 123; @B, pp. 456-459]"),
        (custom("{{", "}}"), "{{Alias-A, p. 123; B, pp. 456-459}}"),
    ]
    .into_iter()
    .enumerate()
    {
        draft(&path, &paragraph(marker), &[])?;
        let doc = Draft::open_with(&path, &syntax)?.bind(&data)?;
        let review = Review::read(doc.inventory())?;
        let layout = review.render(&apa, "en-US")?;
        assert!(matches!(
            review.render(&nlm, "en-US"),
            Err(Issue::HiddenPage)
        ));
        let destination = dir.path().join(format!("submission{index}.docx"));
        assert_eq!(
            doc.word_standard_copy(&destination),
            Err(Error::Unsupported)
        );
        assert_eq!(
            doc.word_rendered_copy(&destination, &layout.rendered),
            Err(Error::Unsupported)
        );
        assert_eq!(
            doc.csl_copy(&destination, &layout.rendered, &layout.snapshot),
            Err(Error::Unsupported)
        );
        assert!(!destination.exists());
        doc.submission_rendered_copy(&destination, &layout.rendered)?;
        let displayed = Draft::preview(&destination)?.1.remove(0).text;
        assert!(
            displayed.contains("123") && displayed.contains("456") && displayed.contains("459"),
            "{displayed}"
        );
        assert!(!displayed.contains("Alias-A"));
    }
    let aliases = HashMap::from([("Old".into(), "Alias-A".into())]);
    draft(&path, &paragraph("[[cite:Old, p. 2; Alias-A, p. 3]]"), &[])?;
    assert!(matches!(
        Draft::open(&path)?.bind_with_aliases(&data, &aliases),
        Err(Error::Unresolved)
    ));
    Ok(())
}

#[test]
fn chapters_and_sections_survive_rendering_and_never_become_word_pages() -> Test {
    use reference_citation::catalog::Catalog;
    use reference_word_docx::review::{Issue, Review};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("positions.docx");
    let data = binding::library()?;
    let catalog = Catalog::open(dir.path().join("styles"))?;
    let apa = catalog.resolve("http://www.zotero.org/styles/apa")?;
    let nlm = catalog.resolve(binding::NLM)?;
    for locator in ["chap. 3", "sec. 2.1"] {
        let marker = Syntax::Standard.format(&["B".into()], Some(locator))?;
        draft(&path, &paragraph(&marker), &[])?;
        let original = fs::read(&path)?;
        let parsed = Draft::open(&path)?;
        assert_eq!(parsed.sites()[0].page.as_deref(), Some(locator));
        let doc = parsed.bind(&data)?;
        let review = Review::read(doc.inventory())?;
        assert!(matches!(
            review.render(&nlm, "en-US"),
            Err(Issue::HiddenPage)
        ));
        let layout = review.render(&apa, "en-US")?;
        let destination = dir.path().join(format!("{locator}.docx"));
        assert_eq!(
            doc.word_rendered_copy(&destination, &layout.rendered),
            Err(Error::Unsupported)
        );
        assert!(!destination.exists());
        doc.submission_rendered_copy(&destination, &layout.rendered)?;
        let displayed = Draft::preview(&destination)?.1.remove(0).text;
        assert!(
            displayed.contains(if locator.starts_with("chap") {
                "Chapter"
            } else {
                "Section"
            }),
            "{displayed}"
        );
        assert!(
            displayed.contains(if locator.starts_with("chap") {
                "3"
            } else {
                "2.1"
            }),
            "{displayed}"
        );
        assert_eq!(fs::read(&path)?, original);
    }
    for bad in ["sec. 1..3", "sec. 0", "chap. -2", "chap. A", "sec. 4; B"] {
        assert!(Syntax::Standard.format(&["B".into()], Some(bad)).is_err());
    }
    Ok(())
}

#[test]
fn explicit_manuscript_affixes_and_author_suppression_stay_local() -> Test {
    use reference_citation::catalog::Catalog;
    use reference_word_docx::review::Review;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("affixes.docx");
    let catalog = Catalog::open(dir.path().join("styles"))?;
    let apa = catalog.resolve("http://www.zotero.org/styles/apa")?;
    let nlm = catalog.resolve(binding::NLM)?;
    let marker = "[[cite:B, p. 45 | suppress-author | prefix=see | suffix=here]] [[cite:B]]";
    draft(&path, &paragraph(marker), &[])?;
    let doc = Draft::open(&path)?.bind(&binding::library()?)?;
    let review = Review::read(doc.inventory())?;
    let layout = review.render(&apa, "en-US")?;
    let text = |line: &[Run]| line.iter().map(|s| s.text.as_str()).collect::<String>();
    let first = text(&layout.rendered.citations[0]);
    assert_eq!(first, "see (2020, p. 45) here");
    assert_eq!(text(&layout.rendered.citations[1]), "(Rowan, 2020)");
    assert!(text(&layout.rendered.bibliography[0]).contains("Rowan"));
    assert!(review.render(&nlm, "en-US").is_err());
    for invalid in [
        "B | prefix=",
        "B | suffix=one | suffix=two",
        "B | omit-name",
        "B | prefix=bad\\switch",
        "Alias-A; B | suppress-author",
        "B | prefix=one; B",
    ] {
        draft(&path, &paragraph(&format!("[[cite:{invalid}]]")), &[])?;
        assert!(Draft::open(&path).is_err(), "{invalid}");
    }
    Ok(())
}
