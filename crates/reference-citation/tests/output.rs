use reference_citation::{Run, output::Document};

#[test]
fn clipboard_and_files_share_safe_text_and_markup() -> Result<(), Box<dyn std::error::Error>> {
    let work = vec![
        Run {
            text: "<script>&".into(),
            bold: true,
            url: Some("javascript:alert(1)".into()),
            ..Run::default()
        },
        Run {
            text: "Journal".into(),
            italic: true,
            url: Some("https://example.org/?a=1&b=2".into()),
            ..Run::default()
        },
    ];
    let number = vec![Run {
        text: "1-3".into(),
        superscript: true,
        ..Run::default()
    }];
    let document = Document::new(&[work, number], true)?;
    assert_eq!(document.plain, "<script>&Journal\n1-3");
    assert!(document.lossy);
    assert!(!document.html.contains("javascript:"));
    assert!(
        document
            .html
            .contains("<strong>&lt;script&gt;&amp;</strong>")
    );
    assert!(
        document
            .html
            .contains("href=\"https://example.org/?a=1&amp;b=2\"")
    );
    assert!(document.html.contains("<em>Journal</em>"));
    assert!(document.html.contains("<sup>1-3</sup>"));
    assert!(document.html.contains("text-indent:-"));
    let temp = tempfile::tempdir()?;
    let page = temp.path().join("test.html");
    document.save(&page, true)?;
    let before = std::fs::read_to_string(&page)?;
    assert!(before.contains("charset=\"utf-8\"") && before.contains(&document.html));
    assert!(document.save(&page, false).is_err());
    assert_eq!(std::fs::read_to_string(&page)?, before);
    let text = temp.path().join("test.txt");
    document.save(&text, false)?;
    assert_eq!(std::fs::read_to_string(text)?, document.plain);
    Ok(())
}

#[test]
fn never_export_a_partial_or_invalid_selection() {
    assert!(Document::new(&[], false).is_err());
    assert!(Document::new(&[vec![]], false).is_err());
    assert!(
        Document::new(
            &[vec![Run {
                text: "a\0b".into(),
                ..Run::default()
            }]],
            false
        )
        .is_err()
    );
}
