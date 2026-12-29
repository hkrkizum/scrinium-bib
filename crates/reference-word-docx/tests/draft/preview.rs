//! The reading view is a projection of the same snapshot used for publication.
use super::*;
use reference_word_docx::draft::Paragraph;

#[test]
fn visible_ranges_track_utf8_and_escaped_fragmented_tags_in_reading_order() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let body = format!(
        r#"<w:p><w:pPr><w:tabs><w:tab w:pos="400"/></w:tabs></w:pPr>
        <w:r><w:t>&#x8ad6;&amp; </w:t><w:tab/><w:t>[@Al</w:t></w:r>
        <w:proofErr w:type="spellStart"/>
        <w:r><w:rPr><w:i/></w:rPr><w:t>ias-A]</w:t><w:br/><w:t>see [@B, p. 8]!</w:t></w:r></w:p>
        <w:p/><w:tbl><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>"#,
        paragraph("Table [@Alias-A; @B]")
    );
    draft(&path, &body, &[])?;
    let original = fs::read(&path)?;
    let (draft, lines): (Draft, Vec<Paragraph>) = Draft::preview(&path)?;
    assert_eq!(lines.len(), 3);
    assert_eq!(lines[0].text, "\u{8ad6}& \t[@Alias-A]\nsee [@B, p. 8]!");
    assert_eq!(lines[1], Paragraph::default());
    assert_eq!(lines[2].text, "Table [@Alias-A; @B]");
    assert_eq!(lines[0].sites.len(), 2);
    assert_eq!(lines[2].sites.len(), 1);
    for (ordinal, (p, (range, site))) in lines
        .iter()
        .flat_map(|p| p.sites.iter().map(move |s| (p, s)))
        .enumerate()
    {
        assert_eq!(*site, ordinal);
        assert_eq!(p.text[range.clone()], draft.sites()[ordinal].text);
        assert!(p.issues.is_empty());
    }
    assert_eq!(draft.sites(), Draft::open(&path)?.sites());
    let doc = draft.bind(&binding::library()?)?;
    assert_eq!(doc.inventory().citations.len(), 3);
    assert_eq!(fs::read(&path)?, original);
    Ok(())
}

#[test]
fn diagnostics_recover_locally_but_never_allow_partial_publication() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let body = format!(
        "{}{}{}",
        paragraph("First [@Alias-A] [@B, p. 0] [@B]"),
        paragraph("Near [@broken [@Alias-A] and [@Unfinished"),
        paragraph("Last [@B]"),
    );
    draft(&path, &body, &[])?;
    let (partial, lines) = Draft::preview(&path)?;
    let marks = lines
        .iter()
        .flat_map(|p| p.issues.iter().map(|r| &p.text[r.clone()]))
        .collect::<Vec<_>>();
    assert_eq!(marks, ["[@B, p. 0]", "[@broken ", "[@Unfinished"]);
    assert_eq!(partial.sites().len(), 4);
    assert_eq!(lines[2].sites, [(5..9, 3)]);
    assert!(matches!(
        partial.bind(&binding::library()?),
        Err(Error::Unsupported)
    ));
    assert!(matches!(Draft::open(&path), Err(Error::Unsupported)));
    Ok(())
}

#[test]
fn malformed_layout_is_diagnostic_even_if_plain_text_looks_valid() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let body = r#"<w:p><w:r><w:t>[@Alias</w:t><w:br/><w:t>-A] </w:t></w:r>
        <w:hyperlink><w:r><w:t>Click [@B]</w:t></w:r></w:hyperlink>
        <w:r><w:cr/><w:t>[@B]</w:t></w:r></w:p>"#;
    draft(&path, body, &[])?;
    let (partial, lines) = Draft::preview(&path)?;
    let p = &lines[0];
    assert_eq!(p.text, "[@Alias\n-A] Click [@B]\n[@B]");
    assert_eq!(p.issues.len(), 2);
    assert_eq!(&p.text[p.issues[0].clone()], "[@Alias\n-A]");
    assert_eq!(&p.text[p.issues[1].clone()], "[@B]");
    assert_eq!(partial.sites().len(), 1);
    assert!(matches!(
        partial.bind(&binding::library()?),
        Err(Error::Unsupported)
    ));
    Ok(())
}

#[test]
fn private_fields_styles_and_secondary_text_cannot_leak_into_context() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:style w:styleId="Base"><w:rPr><w:vanish/></w:rPr></w:style><w:style w:styleId="Derived"><w:basedOn w:val="Base"/></w:style></w:styles>"#
    );
    let header = format!(
        r#"<w:hdr xmlns:w="{W}">{}</w:hdr>"#,
        paragraph("private header")
    );
    let extras = [
        ("word/styles.xml", styles.as_str()),
        ("word/header1.xml", header.as_str()),
    ];
    let body = r#"<w:p><w:r><w:t>Begin </w:t></w:r>
        <w:r><w:rPr><w:rStyle w:val="Derived"/></w:rPr><w:t>private note</w:t></w:r>
        <w:r><w:rPr><w:vanish/></w:rPr><w:t>private run</w:t></w:r>
        <w:fldSimple w:instr=" AUTHOR "><w:r><w:t>private name</w:t></w:r></w:fldSimple>
        <w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>FILENAME</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>private path</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r>
        <w:r><w:t>[@B] end</w:t></w:r></w:p>"#;
    draft(&path, body, &extras)?;
    let (_, lines) = Draft::preview(&path)?;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, "Begin [@B] end");
    assert_eq!(lines[0].sites, [(6..10, 0)]);
    for private in [
        "private note",
        "private run",
        "private name",
        "private path",
    ] {
        draft(&path, &body.replace(private, "[@Private]"), &extras)?;
        assert!(matches!(Draft::preview(&path), Err(Error::Unsupported)));
    }
    Ok(())
}

#[test]
fn empty_nested_layout_cannot_hide_a_broken_marker_or_enable_partial_output() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let body = r#"<w:p><w:r><w:t>[@B] [</w:t>
        <w:drawing><w:txbxContent><w:p/></w:txbxContent></w:drawing>
        <w:t>@Alias-A]</w:t></w:r></w:p>"#;
    draft(&path, body, &[])?;
    assert!(matches!(Draft::open(&path), Err(Error::Unsupported)));
    let (partial, lines) = Draft::preview(&path)?;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].issues.len(), 1);
    assert_eq!(lines[0].issues[0], 5..15);
    assert!(matches!(
        partial.bind(&binding::library()?),
        Err(Error::Unsupported)
    ));
    Ok(())
}

#[test]
fn rejects_private_manuscripts_and_limits_the_number_of_diagnostics() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let notes = format!(
        r#"<w:footnotes xmlns:w="{W}"><w:footnote>{}</w:footnote></w:footnotes>"#,
        paragraph("[@Private]")
    );
    draft(&path, &paragraph("Test"), &[("word/footnotes.xml", &notes)])?;
    assert!(matches!(Draft::preview(&path), Err(Error::Unsupported)));
    let body = r#"<w:p><w:del><w:r><w:delText>private deletion</w:delText></w:r></w:del></w:p>"#;
    draft(&path, body, &[])?;
    assert!(matches!(Draft::preview(&path), Err(Error::Unsupported)));
    draft(&path, &paragraph(&"[@]".repeat(10_001)), &[])?;
    assert!(matches!(Draft::preview(&path), Err(Error::TooLarge)));
    Ok(())
}
