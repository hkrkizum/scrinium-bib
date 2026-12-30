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
