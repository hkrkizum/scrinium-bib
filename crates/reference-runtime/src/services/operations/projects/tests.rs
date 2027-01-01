use super::*;

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn importing_a_chapter_only_offers_its_declared_bibliography() -> Test {
    let root = tempfile::tempdir()?;
    let file = root.path().join("draft.qmd");
    let json = root.path().join("refs.json");
    std::fs::write(&file, "---\nbibliography: refs.json\n---\n[@A]")?;
    std::fs::write(&json, "[]")?;
    let result = Registration::Existing(Format::CslJson, None).run(
        &root.path().join("unused.sqlite3"),
        "Draft",
        &file,
    )?;
    assert!(matches!(result, Decision::Choose(paths) if paths == [json]));
    assert_eq!(std::fs::read_dir(root.path())?.count(), 2);
    Ok(())
}

#[test]
fn a_syntax_confirmation_belongs_to_the_same_document_revision() -> Test {
    let root = tempfile::tempdir()?;
    let file = root.path().join("draft.odt");
    let mut odt = craft_odf::PackageWriter::new(craft_odf::mime::TEXT);
    let content = r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:text><text:p>[[cite:Old]] {{New}}</text:p></office:text></office:body></office:document-content>"#;
    odt.file("content.xml", "text/xml", content.as_bytes());
    std::fs::write(&file, odt.finish()?)?;
    let syntax = Syntax::Custom {
        open: "{{".into(),
        close: "}}".into(),
    };
    let review = impact::compare(&file, &Syntax::Standard, syntax.clone())?;
    assert_eq!(review.rows.len(), 2);
    assert!(review.applies_to(&file, &Syntax::Standard, &syntax));
    assert!(!review.applies_to(&file, &Syntax::Pandoc, &syntax));
    assert!(!review.applies_to(&root.path().join("other.odt"), &Syntax::Standard, &syntax));
    std::fs::write(&file, "changed")?;
    assert_eq!(review.verify(), Err("project-syntax-stale"));
    Ok(())
}

#[test]
fn manual_selection_keeps_explicit_chapters_and_optional_config_only() {
    let base = Path::new("report");
    let chapters = paths(
        base,
        " one.qmd \n\none.qmd\r\nchapters/two.QMD\n_quarto.yml",
    );
    assert_eq!(
        chapters,
        Some(vec![
            base.join("one.qmd"),
            base.join("chapters/two.QMD"),
            base.join("_quarto.yml")
        ])
    );
    for invalid in [
        "",
        "_quarto.yml",
        "notes.docx",
        "a.qmd\nrefs.json",
        "a\tb.qmd",
    ] {
        assert!(paths(base, invalid).is_none());
    }
}

#[test]
fn page_input_is_independent_of_marker_syntax_and_cannot_inject_an_extra_citation() {
    assert_eq!(page_locator(" 45 ").as_deref(), Some("p. 45"));
    assert_eq!(page_locator("45-47").as_deref(), Some("pp. 45-47"));
    for bad in ["", "4-", "45; @b", "3]", "-1", "2-1", "0", "1\n9"] {
        assert!(page_locator(bad).is_none());
    }
}

#[test]
fn chapter_or_section_can_be_copied_without_injecting_other_citations() {
    for locator in ["chap. 4", "sec. 2.1"] {
        assert_eq!(page_locator(locator).as_deref(), Some(locator));
    }
    for invalid in ["sec. -1", "sec. 4; B", "chap. 4 | suffix=test", "sec. .."] {
        assert!(page_locator(invalid).is_none());
    }
}
