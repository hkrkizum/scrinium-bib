use super::*;

#[test]
fn separate_fingerprints_and_fields() -> Result {
    let a = native("Cloud atlas")?;
    let b = native("Study 1 atlas")?;
    assert_ne!(a, b);
    let mut first = Package::open(&a)?;
    let main = first.xml(MAIN, MIB)?;
    let fields = word(&main)?;
    assert_eq!(
        fields.instructions,
        [
            r" CITATION SCR1 \l 1033 ",
            r" CITATION SCR2 \l 1033 ",
            r" CITATION SCR1 \l 1033 ",
            " BIBLIOGRAPHY "
        ]
    );
    let data = first.xml("customXml/item1.xml", MIB)?;
    assert!(data.contains("Cloud atlas"));
    assert!(data.contains("Rain atlas"));
    assert_eq!(data.matches("Scrinium:1:").count(), 2);
    assert!(data.contains("2522fc5b0790b85521f5c64a2e36d6ee4515525555682062a8723dbd530729a8"));
    assert!(fields.locks.iter().all(|v| !*v));
    assert!(submission(&a, &fields.lines).is_err());
    Ok(())
}

#[test]
fn split_markers_survive_word_runs_and_odt_spans() -> Result {
    let input = draft("NotInProject", r#"<w:p><w:r><w:t>Last</w:t></w:r></w:p>"#)?;
    let mut zip = Package::open(&input)?;
    let xml = zip.xml(MAIN, MIB)?;
    assert!(!xml.contains("[[cite:Alpha]]"));
    assert_eq!(
        word(&xml)?.lines,
        [
            HEADER,
            "First [[cite:Alpha]] end",
            "Second [[cite:Beta]]",
            "Repeat [[cite:NotInProject]]",
            "Last"
        ]
    );
    let bytes = odt("Alpha", "", None)?;
    let mut copy = Package::open(&bytes)?;
    assert_eq!(copy.0.by_index(0)?.name()?, "mimetype");
    assert_eq!(
        copy.0.by_index(0)?.compression(),
        zip::CompressionMethod::Stored
    );
    let text = copy.xml("content.xml", MIB)?;
    assert!(!text.contains("[[cite:Alpha]] end"));
    assert_eq!(odt_lines(&text)?[1], "First [[cite:Alpha]] end");
    assert!(verify_odt(&bytes, &bytes).is_err());
    Ok(())
}

#[test]
fn repeated_citations_and_titles_must_match() -> Result {
    let mut lines = [
        HEADER,
        "First (1) end",
        "Second (2)",
        "Repeat (1)",
        "Alpha sample",
        "Beta sample",
    ]
    .map(String::from);
    verify_lines(&lines, true)?;
    for (i, text) in [
        (0, "changed"),
        (1, "First (1)"),
        (2, "Second (20)"),
        (3, "Repeat (2)"),
        (4, "Alpha sample Alpha sample"),
        (5, ""),
    ] {
        let old = std::mem::replace(&mut lines[i], text.into());
        assert!(verify_lines(&lines, true).is_err());
        assert!(verify_lines(&lines, false).is_err());
        lines[i] = old;
    }
    assert!(verify_lines(&lines[..3], true).is_err());
    Ok(())
}

#[test]
fn reject_wrong_pdf_page_count_and_incomplete_frames() -> Result {
    let mut output = vec![];
    frame(&mut output, &json!({"Ready":1}))?;
    frame(
        &mut output,
        &json!({"Image":{"text":format!("{HEADER} First (1) end\nSecond (2) Repeat (1) Alpha sample Beta sample")}}),
    )?;
    pdf_text(&output)?;
    assert!(pdf_text(&output[..output.len() - 1]).is_err());
    let index = output
        .iter()
        .position(|&v| v == b'1')
        .ok_or("missing page count")?;
    output[index] = b'2';
    assert!(pdf_text(&output).is_err());
    Ok(())
}

#[test]
fn short_revision_can_match_previous_zip_size_without_altering_parts() -> Result {
    let original = draft("Alpha", "")?;
    let longer = draft(
        "Alpha",
        r#"<w:p><w:r><w:br w:type="page"/><w:t>Unusual text for extra page</w:t></w:r></w:p>"#,
    )?;
    let revised = pad_zip(&original, longer.len())?;
    assert_eq!(revised.len(), longer.len());
    assert_eq!(parts(&revised)?, parts(&original)?);
    assert!(pad_zip(&original, 1).is_err());
    Ok(())
}

#[test]
fn odt_page_requires_ink_searchable_split_marker_and_correct_whitespace() -> Result {
    let atlas = b"First [[cite:Alpha]] end A   \t[[cite:Beta]]";
    let mut frame = (atlas.len() as u32).to_le_bytes().to_vec();
    frame.extend_from_slice(atlas);
    for n in [1_u32, 1, 1, 0] {
        frame.extend_from_slice(&n.to_le_bytes());
    }
    frame.extend_from_slice(&[20, 255, 255, 255]);
    odt_page(&frame)?;
    let n = frame.len();
    frame[n - 4] = 255;
    assert!(odt_page(&frame).is_err());
    frame[n - 4] = 20;
    frame[4] = b'X';
    assert!(odt_page(&frame).is_err());
    assert!(odt_page(&frame[..8]).is_err());
    Ok(())
}
