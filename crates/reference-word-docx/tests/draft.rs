//! Unmanaged DOCX input authored with bracketed project keys.
use reference_word_docx::{
    Error,
    draft::{Draft, Syntax},
};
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
    let doc = Draft::open_with(&path, &Syntax::Pandoc)?;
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

fn check_reflow(path: &Path, piece: &str, hint: &str) -> Test {
    use reference_word_docx::{Rendered, Run};

    let dest = path
        .with_file_name("formatted")
        .with_extension(path.extension().ok_or("extension")?);
    let (_, lines) = Draft::preview(path)?;
    assert_eq!(lines[0].text, "See [[cite:Alias-A]].");
    assert_eq!(lines[0].sites, [(4..20, 0)]);
    let rendered = Rendered {
        citations: vec![vec![Run {
            text: "(1)".into(),
            ..Run::default()
        }]],
        bibliography: vec![],
    };
    Draft::open(path)?
        .bind(&binding::library()?)?
        .submission_rendered_copy(&dest, &rendered)?;
    assert!(binding::part(&dest, piece)?.contains(hint));
    assert_eq!(Draft::preview(&dest)?.1[0].text, "See (1).");
    Ok(())
}

#[test]
fn docx_automatic_reflow_preserves_citations() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.docx");
    let hint = "<w:lastRenderedPageBreak/>";
    draft(
        &path,
        &paragraph(&format!("See [[cite:Ali</w:t>{hint}<w:t>as-A]].")),
        &[],
    )?;
    check_reflow(&path, DOC, hint)
}

#[test]
fn ignores_plain_prose_but_refuses_malformed_or_ambiguous_markers() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    draft(&path, &paragraph("a@b.test [1] and @something"), &[])?;
    assert!(Draft::open_with(&path, &Syntax::Pandoc)?.sites().is_empty());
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
            matches!(
                Draft::open_with(&path, &Syntax::Pandoc),
                Err(Error::Unsupported)
            ),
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
        "<w:p><w:r><w:t>[[cite:a</w:t><w:br/><w:t>b]]</w:t></w:r></w:p>",
        "<w:p><w:ins><w:r><w:t>[[cite:a]]</w:t></w:r></w:ins></w:p>",
        "<w:p><w:hyperlink><w:r><w:t>[[cite:a]]</w:t></w:r></w:hyperlink></w:p>",
        r#"<w:p><w:fldSimple w:instr=" PAGE "><w:r><w:t>[[cite:a]]</w:t></w:r></w:fldSimple></w:p>"#,
        r#"<w:p><w:r><w:fldChar w:fldCharType="begin"/></w:r><w:r><w:instrText>PAGE</w:instrText></w:r><w:r><w:fldChar w:fldCharType="separate"/></w:r><w:r><w:t>[[cite:a]]</w:t></w:r><w:r><w:fldChar w:fldCharType="end"/></w:r></w:p>"#,
        r#"<w:p><w:fldSimple w:instr=" CITATION Other "><w:r><w:t>[1]</w:t></w:r></w:fldSimple></w:p>"#,
    ] {
        draft(&path, &format!("{}{bad}", paragraph("[[cite:OK]]")), &[])?;
        assert!(Draft::open(&path).is_err(), "{bad}");
    }
    let notes = format!(
        r#"<w:footnotes xmlns:w="{W}"><w:footnote>{}</w:footnote></w:footnotes>"#,
        paragraph("[[cite:Other]]")
    );
    draft(
        &path,
        &paragraph("[[cite:OK]]"),
        &[("word/footnotes.xml", &notes)],
    )?;
    assert!(matches!(Draft::open(&path), Err(Error::Unsupported)));
    Ok(())
}

#[test]
fn page_proof_reads_only_the_checked_draft_even_before_binding() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("edited.docx");
    for body in ["", "[[cite:Unknown]]", "[[cite:Incomplete"] {
        draft(&path, &paragraph(body), &[])?;
        let bytes = fs::read(&path)?;
        let (draft, _) = Draft::preview(&path)?;
        let proof = draft.proof();
        drop(draft);
        assert_eq!(proof.read()?, bytes);
        let mut changed = bytes;
        changed[0] ^= 1;
        fs::write(&path, &changed)?;
        assert_eq!(proof.read(), Err(Error::Changed));
        assert_eq!(fs::read(&path)?, changed);
    }
    Ok(())
}

#[test]
fn raw_proof_excludes_concealed_prose_even_when_the_renderer_ignores_word_flags() -> Test {
    use std::io::{Cursor, Read};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("hidden.docx");
    let body = "<w:p><w:r><w:rPr><w:webHidden/></w:rPr><w:t>secret</w:t></w:r><w:r><w:t>readable [[cite:Unknown]]</w:t></w:r></w:p>";
    draft(&path, body, &[])?;
    let original = fs::read(&path)?;
    let (draft, _) = Draft::preview(&path)?;
    let mut zip = zip::ZipArchive::new(Cursor::new(draft.proof().read()?))?;
    let mut text = String::new();
    zip.by_name(DOC)?.read_to_string(&mut text)?;
    assert!(text.contains("readable [[cite:Unknown]]") && !text.contains("secret"));
    assert_eq!(fs::read(&path)?, original);
    Ok(())
}

#[test]
fn rendering_masks_hidden_text_without_removing_it_from_submission_copies() -> Test {
    use reference_word_docx::{Rendered, Run};
    use std::io::{Cursor, Read};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("original.docx");
    let output = dir.path().join("submission.docx");
    let body = "<w:p><w:r><w:rPr><w:specVanish/></w:rPr><w:t>secret</w:t></w:r><w:r><w:t>readable [[cite:B]]</w:t></w:r></w:p>";
    draft(&path, body, &[])?;
    let doc = Draft::open(&path)?.bind(&binding::library()?)?;
    let run = |text: &str| {
        vec![Run {
            text: text.into(),
            ..Run::default()
        }]
    };
    let rendered = Rendered {
        citations: vec![run("(1)")],
        bibliography: vec![run("Reference")],
    };
    doc.submission_rendered_copy(&output, &rendered)?;
    assert!(binding::part(&output, DOC)?.contains("secret"));
    let mut zip = zip::ZipArchive::new(Cursor::new(doc.submission_bytes(&rendered)?))?;
    let mut text = String::new();
    zip.by_name(DOC)?.read_to_string(&mut text)?;
    assert!(text.contains("readable") && text.contains("(1)") && !text.contains("secret"));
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
        assert_eq!(
            Draft::open_with(&path, &Syntax::Pandoc).is_ok(),
            count == MAX_GROUP
        );
    }
    Ok(())
}

#[path = "draft/output.rs"]
mod output;

#[path = "draft/complex.rs"]
mod complex;

#[path = "draft/preview.rs"]
mod preview;

#[path = "draft/odt.rs"]
mod odt;

#[path = "draft/syntax.rs"]
mod syntax;

#[test]
fn privacy_flags_report_property_categories_without_echoing_values_or_changing_files() -> Test {
    use reference_word_docx::{Document, PrivacyField::*};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.docx");
    let core = r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:creator>Private Alice</dc:creator><cp:lastModifiedBy>Private Bob</cp:lastModifiedBy></cp:coreProperties>"#;
    let app = r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Company>Private company</Company></Properties>"#;
    draft(
        &path,
        &paragraph("[[cite:Alias-A]]"),
        &[
            ("docProps/core.xml", core),
            ("docProps/app.xml", app),
            ("docProps/thumbnail.jpeg", "private pixels"),
        ],
    )?;
    let original = fs::read(&path)?;
    let expected = vec![Creator, LastEditor, Company, Thumbnail];
    assert_eq!(Document::open(&path)?.privacy_fields()?, expected);
    assert_eq!(
        Draft::open(&path)?
            .bind(&binding::library()?)?
            .privacy_fields()?,
        expected
    );
    assert_eq!(fs::read(&path)?, original);
    Ok(())
}

#[test]
fn privacy_flags_ignore_blanks_unrelated_xml_and_body_images() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.docx");
    let core = r#"<cp:coreProperties xmlns:cp="http://schemas.openxmlformats.org/package/2006/metadata/core-properties" xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:creator> &#x20; </dc:creator><cp:lastModifiedBy/><creator>other namespace</creator></cp:coreProperties>"#;
    draft(
        &path,
        &paragraph("Company"),
        &[
            ("docProps/core.xml", core),
            ("word/media/thumbnail.png", "image"),
            (
                "extra.xml",
                r#"<dc:creator xmlns:dc="http://purl.org/dc/elements/1.1/">private</dc:creator>"#,
            ),
        ],
    )?;
    assert!(
        reference_word_docx::Document::open(&path)?
            .privacy_fields()?
            .is_empty()
    );
    Ok(())
}

#[test]
fn manager_is_detected_in_source_and_submission_without_returning_its_value() -> Test {
    use reference_citation::catalog::Catalog;
    use reference_word_docx::{Document, review::Review};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.docx");
    let app = r#"<Properties xmlns="http://schemas.openxmlformats.org/officeDocument/2006/extended-properties"><Manager>Private manager</Manager></Properties>"#;
    draft(
        &path,
        &paragraph("[[cite:Alias-A]]"),
        &[("docProps/app.xml", app)],
    )?;
    let original = fs::read(&path)?;
    let doc = Draft::open(&path)?.bind(&binding::library()?)?;
    let fields = doc.privacy_fields()?;
    assert_eq!(fields, [reference_word_docx::PrivacyField::Manager]);
    let style = Catalog::open(dir.path().join("styles"))?.resolve(binding::NLM)?;
    let layout = Review::read(doc.inventory())?.render(&style, "en-US")?;
    let output = dir.path().join("submission.docx");
    doc.submission_rendered_copy(&output, &layout.rendered)?;
    assert_eq!(Document::open(&output)?.privacy_fields()?, fields);
    assert_eq!(fs::read(path)?, original);
    Ok(())
}
