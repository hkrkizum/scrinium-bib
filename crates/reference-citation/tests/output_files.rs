//! Portable documents use only public rich-text runs from the preview.

use reference_citation::{Run, output::Document};
use std::fs;

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn text(value: &str) -> Run {
    Run {
        text: value.into(),
        ..Run::default()
    }
}

#[test]
fn unicode_rtf_escapes_instructions_and_preserves_paragraphs_and_emphasis() -> TestResult {
    let rows = [
        vec![
            Run {
                bold: true,
                italic: true,
                ..text("\u{65e5}\u{8a9e}\u{1f680}")
            },
            text(" {\\object}\r\nA\tB"),
            Run {
                superscript: true,
                ..text("1")
            },
        ],
        vec![
            text("H"),
            Run {
                subscript: true,
                ..text("2")
            },
            text("O"),
        ],
    ];
    let rtf = Document::rtf(&rows, true)?;
    assert!(rtf.is_ascii() && rtf.starts_with(r"{\rtf1\ansi") && rtf.ends_with('}'));
    assert!(rtf.contains(r"\uc1"));
    assert!(rtf.contains(r"{\b\i \u26085?\u-30050?\u-10179?\u-8576?}"));
    assert!(rtf.contains(r"\{\\object\}\line A\tab B"));
    assert!(rtf.contains(r"{\super 1}"));
    assert!(rtf.contains(r"{\sub 2}"));
    assert_eq!(rtf.matches(r"\pard\li480\fi-480").count(), 2);
    assert_eq!(rtf.matches("\\par\n").count(), 2);
    assert!(!Document::rtf(&rows, false)?.contains(r"\fi-"));
    Ok(())
}

#[test]
fn safe_links_survive_but_data_cannot_inject_field_instructions() -> TestResult {
    let links = [
        "https://example.org/?a=1&b=2",
        "file:///tmp/document",
        "https://name:password@example.org/",
        "javascript:alert(1)",
        "https://example.org/\" }{\\field DDE",
        "https://example.org/\ncontrol",
    ];
    let rows = [links
        .into_iter()
        .map(|url| Run {
            url: Some(url.into()),
            italic: true,
            ..text("visible")
        })
        .collect()];
    let rtf = Document::rtf(&rows, false)?;
    assert_eq!(rtf.matches(r"\field").count(), 1);
    // Pandoc's RTF reader silently drops even the visible label unless
    // the instruction is nested in its own group.
    assert!(rtf.contains(r#"{\*\fldinst{HYPERLINK "https://example.org/?a=1&b=2"}}"#));
    assert!(rtf.contains(r"{\fldrslt {\i visible}}"));
    assert_eq!(rtf.matches("visible").count(), links.len());
    assert!(!rtf.contains("DDE"));
    assert_eq!(
        Document::new(&rows, false)?.html.matches("href=").count(),
        1
    );
    Ok(())
}

#[test]
fn printable_html_has_only_the_fixed_print_script_and_no_external_dependencies() -> TestResult {
    let dir = tempfile::tempdir()?;
    let html = dir.path().join("output.html");
    let rows = [vec![Run {
        url: Some("data:text/html,<script>bad()</script>".into()),
        bold: true,
        ..text("</script><script>bad()</script>")
    }]];
    Document::save_printable(&html, &rows, true)?;
    let page = fs::read_to_string(&html)?;
    assert!(page.contains("default-src 'none'"));
    assert_eq!(page.matches("<script").count(), 1);
    assert!(page.contains("<script>window.print()</script>"));
    assert!(page.contains("Ctrl+P") && page.contains("@media print"));
    assert!(page.contains(&Document::new(&rows, true)?.html));
    assert!(!page.contains("data:text"));
    assert!(Document::save_printable(&html, &[vec![text("other")]], false).is_err());
    assert_eq!(fs::read_to_string(html)?, page);
    Ok(())
}

#[test]
fn invalid_or_existing_destinations_never_publish_partial_or_replacement_data() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("output.rtf");
    for bad in [
        vec![],
        vec![vec![]],
        vec![vec![text("ok")], vec![text("a\0b")]],
    ] {
        assert!(Document::save_rtf(&path, &bad, false).is_err());
        assert!(Document::save_printable(&path, &bad, false).is_err());
        assert_eq!(fs::read_dir(dir.path())?.count(), 0);
    }
    let rows = [vec![text("Original")]];
    Document::save_rtf(&path, &rows, false)?;
    assert!(Document::save_rtf(&path, &[vec![text("New")]], false).is_err());
    assert_eq!(fs::read_to_string(path)?, Document::rtf(&rows, false)?);
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}
