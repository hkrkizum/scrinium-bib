//! Unmanaged DOCX input authored with bracketed project keys.
use reference_word_docx::{Error, draft::Draft};
use std::{fs, io::Write, path::Path};
use zip::{ZipWriter, write::SimpleFileOptions};

type Test = Result<(), Box<dyn std::error::Error>>;
const DOC: &str = "word/document.xml";
const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";
const REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const OFF: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships/";
const TYPES: &str = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;

fn draft(path: &Path, body: &str, extra: &[(&str, &str)]) -> Test {
    let mut zip = ZipWriter::new(fs::File::create(path)?);
    let doc =
        format!(r#"<w:document xmlns:w="{W}"><w:body>{body}<w:sectPr/></w:body></w:document>"#);
    let rels = format!(
        r#"<Relationships xmlns="{REL}"><Relationship Id="rId1" Type="{OFF}officeDocument" Target="{DOC}"/></Relationships>"#
    );
    for &(name, value) in [
        ("[Content_Types].xml", TYPES),
        ("_rels/.rels", rels.as_str()),
        (DOC, doc.as_str()),
    ]
    .iter()
    .chain(extra)
    {
        zip.start_file(name, SimpleFileOptions::default())?;
        zip.write_all(value.as_bytes())?;
    }
    zip.finish()?;
    Ok(())
}

fn paragraph(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

#[test]
fn reads_split_unicode_context_groups_page_ranges_and_entities_in_order() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let body = format!(
        r#"<w:p><w:r><w:t>&#x8ad6;&amp; [</w:t><w:t>@A</w:t></w:r><w:proofErr w:type="spellStart"/><w:r><w:rPr><w:b/></w:rPr><w:t>oki2024] [@A&amp;B; @Reed2023] [@Key, pp. 1&#x2013;3]</w:t></w:r></w:p><w:tbl><w:tr><w:tc>{}</w:tc></w:tr></w:tbl>"#,
        paragraph("[@Key, p. 75]")
    );
    draft(&path, &body, &[])?;
    let doc = Draft::open(&path)?;
    let sites = doc.sites();
    assert_eq!(sites.len(), 4);
    assert_eq!(sites[0].text, "[@Aoki2024]");
    assert_eq!(sites[0].keys, ["Aoki2024"]);
    assert_eq!(sites[1].keys, ["A&B", "Reed2023"]);
    assert_eq!(sites[1].page, None);
    assert_eq!(sites[2].page.as_deref(), Some("1-3"));
    assert_eq!(sites[3].page.as_deref(), Some("75"));
    Ok(())
}

#[test]
fn ignores_plain_prose_but_refuses_malformed_or_ambiguous_markers() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    draft(&path, &paragraph("a@b.test [1] and @something"), &[])?;
    assert!(Draft::open(&path)?.sites().is_empty());
    for invalid in [
        "[@a",
        "[@]",
        "[@a; a]",
        "[@A; @A]",
        "[@a; @b, p. 1]",
        "[@a, pp. 10-9]",
        "[@a, p. 0]",
        "[@a, p. 2\\f]",
        "[@a, p. 2; @b]",
        "[@a.]",
        "[@a [@b]]",
    ] {
        draft(&path, &paragraph(&format!("[@ok] {invalid}")), &[])?;
        assert!(
            matches!(Draft::open(&path), Err(Error::Unsupported)),
            "{invalid}"
        );
    }
    Ok(())
}

#[test]
fn rejects_unsafe_boundaries_and_markers_in_secondary_stories() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    for bad in [
        "<w:p><w:r><w:t>[@a</w:t><w:br/><w:t>b]</w:t></w:r></w:p>",
        "<w:p><w:ins><w:r><w:t>[@a]</w:t></w:r></w:ins></w:p>",
        "<w:p><w:hyperlink><w:r><w:t>[@a]</w:t></w:r></w:hyperlink></w:p>",
        r#"<w:p><w:fldSimple w:instr=" PAGE "><w:r><w:t>[@a]</w:t></w:r></w:fldSimple></w:p>"#,
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>[@a]</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
        r#"<w:p><w:fldSimple w:instr=" CITATION Other "><w:r><w:t>[1]</w:t></w:r></w:fldSimple></w:p>"#,
    ] {
        draft(&path, &format!("{}{bad}", paragraph("[@OK]")), &[])?;
        assert!(Draft::open(&path).is_err(), "{bad}");
    }
    let notes = format!(
        r#"<w:footnotes xmlns:w="{W}"><w:footnote>{}</w:footnote></w:footnotes>"#,
        paragraph("[@Other]")
    );
    draft(
        &path,
        &paragraph("[@OK]"),
        &[("word/footnotes.xml", &notes)],
    )?;
    assert!(matches!(Draft::open(&path), Err(Error::Unsupported)));
    Ok(())
}

#[path = "draft/binding.rs"]
mod binding;

#[test]
fn enforces_the_same_group_size_as_word_copy() -> Test {
    use reference_word_docx::draft::MAX_GROUP;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    for count in [MAX_GROUP, MAX_GROUP + 1] {
        let keys = (1..=count)
            .map(|n| format!("@K{n}"))
            .collect::<Vec<_>>()
            .join("; ");
        draft(&path, &paragraph(&format!("[{keys}]")), &[])?;
        assert_eq!(Draft::open(&path).is_ok(), count == MAX_GROUP);
    }
    Ok(())
}

#[path = "draft/output.rs"]
mod output;

#[path = "draft/complex.rs"]
mod complex;

#[path = "draft/preview.rs"]
mod preview;
