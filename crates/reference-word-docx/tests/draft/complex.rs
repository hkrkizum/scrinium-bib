//! The surrounding manuscript is not a disposable template.
use super::binding::{NLM, library, part};
use super::*;
use reference_citation::catalog::Catalog;
use reference_word_docx::{Document, review::Review};

#[test]
fn hidden_text_can_never_be_promoted_to_a_visible_citation() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    for flag in ["vanish", "webHidden", "specVanish"] {
        for attr in ["", r#" w:val="true""#, r#" w:val="1""#, r#" w:val="on""#] {
            for (first, last) in [("", "[[cite:B]]"), ("[[cite:", "B]]"), ("[[cite:B", "]]")] {
                let xml = format!(
                    "<w:p><w:r><w:t>{first}</w:t></w:r><w:r><w:rPr><w:{flag}{attr}/></w:rPr><w:t>{last}</w:t></w:r></w:p>"
                );
                draft(&path, &xml, &[])?;
                assert!(
                    matches!(Draft::open(&path), Err(Error::Unsupported)),
                    "{xml}"
                );
            }
        }
        let xml = format!(
            r#"<w:p><w:r><w:rPr><w:{flag}/></w:rPr><w:t>hidden prose</w:t></w:r><w:r><w:rPr><w:{flag} w:val="false"/></w:rPr><w:t>[[cite:B]]</w:t></w:r></w:p>"#
        );
        draft(&path, &xml, &[])?;
        assert_eq!(Draft::open(&path)?.sites().len(), 1);
    }
    Ok(())
}

#[test]
fn formatting_one_table_cell_preserves_pictures_notes_comments_math_and_section_layout() -> Test {
    let dir = tempfile::tempdir()?;
    let input = dir.path().join("paper.docx");
    let object = r#"<w:r><w:drawing><a:blip xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships" r:embed="rImage"/></w:drawing></w:r>"#;
    let math = r#"<m:oMath xmlns:m="http://schemas.openxmlformats.org/officeDocument/2006/math"><m:r><m:t>x + 1</m:t></m:r></m:oMath>"#;
    let comment = r#"<w:commentRangeStart w:id="4"/><w:r><w:t>Label</w:t></w:r><w:commentRangeEnd w:id="4"/><w:r><w:commentReference w:id="4"/></w:r>"#;
    let note = r#"<w:r><w:footnoteReference w:id="3"/></w:r>"#;
    let table = format!(
        r#"<w:tbl><w:tblPr/><w:tr><w:tc><w:tcPr/>{}</w:tc></w:tr></w:tbl>"#,
        paragraph("[[cite:B]]")
    );
    let section =
        r#"<w:p><w:pPr><w:sectPr><w:pgSz w:w="12000" w:h="16000"/></w:sectPr></w:pPr></w:p>"#;
    let body = format!("<w:p>{object}{math}{comment}{note}</w:p>{section}{table}");
    let notes = format!(
        r#"<w:footnotes xmlns:w="{W}"><w:footnote w:id="3">{}</w:footnote></w:footnotes>"#,
        paragraph("Annotation")
    );
    let comments = format!(
        r#"<w:comments xmlns:w="{W}"><w:comment w:id="4">{}</w:comment></w:comments>"#,
        paragraph("Comment")
    );
    let rels = format!(
        r#"<Relationships xmlns="{REL}"><Relationship Id="rImage" Type="{OFF}image" Target="media/picture.png"/><Relationship Id="rNotes" Type="{OFF}footnotes" Target="footnotes.xml"/><Relationship Id="rComment" Type="{OFF}comments" Target="comments.xml"/></Relationships>"#
    );
    let attachments = [
        ("word/comments.xml", comments.as_str()),
        ("word/footnotes.xml", notes.as_str()),
        ("word/media/picture.png", "synthetic binary bytes"),
    ];
    let mut other = attachments.to_vec();
    other.push(("word/_rels/document.xml.rels", rels.as_str()));
    draft(&input, &body, &other)?;
    let doc = Draft::open(&input)?.bind(&library()?)?;
    let style = Catalog::open(dir.path())?.resolve(NLM)?;
    let layout = Review::read(doc.inventory())?.render(&style, "en-US")?;
    let native = dir.path().join("native.docx");
    let sub = dir.path().join("submission.docx");
    let locked = dir.path().join("locked.docx");
    doc.word_rendered_copy(&native, &layout.rendered)?;
    doc.submission_rendered_copy(&sub, &layout.rendered)?;
    doc.csl_copy(&locked, &layout.rendered, &layout.snapshot)?;
    for path in [native, sub, locked] {
        Document::open(&path)?;
        for (name, bytes) in attachments {
            assert_eq!(part(&path, name)?, bytes);
        }
        let xml = part(&path, DOC)?;
        for fragment in [
            object,
            math,
            comment,
            note,
            section,
            "<w:tblPr/>",
            "<w:tcPr/>",
        ] {
            assert!(xml.contains(fragment), "{fragment}");
        }
        let parsed = roxmltree::Document::parse(&xml)?;
        let cell = parsed
            .descendants()
            .find(|n| n.has_tag_name((W, "tc")))
            .ok_or("cell")?;
        let text = cell
            .descendants()
            .filter(|n| n.has_tag_name((W, "t")))
            .filter_map(|n| n.text())
            .collect::<String>();
        assert_eq!(text, "(1)");
        assert!(xml.find("</w:tbl>") < xml.find("Study 3"));
        assert!(xml.ends_with("<w:sectPr/></w:body></w:document>"));
    }
    Ok(())
}

#[test]
fn word_xml_part_casing_cannot_hide_markers_or_revision_settings() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let notes = format!(
        r#"<w:hdr xmlns:w="{W}">{}</w:hdr>"#,
        paragraph("[[cite:B]]")
    );
    let settings = format!(r#"<w:settings xmlns:w="{W}"><w:trackRevisions/></w:settings>"#);
    let styles = format!(
        r#"<w:styles xmlns:w="{W}"><w:docDefaults><w:rPrDefault><w:rPr><w:vanish/></w:rPr></w:rPrDefault></w:docDefaults></w:styles>"#
    );
    for (part, data) in [
        ("word/header1.XML", notes),
        ("Word/settings.xml", settings),
        ("WORD/styles.Xml", styles),
    ] {
        draft(&path, &paragraph("[[cite:Alias-A]]"), &[(part, &data)])?;
        assert!(
            matches!(Draft::preview(&path), Err(Error::Unsupported)),
            "{part}"
        );
    }
    Ok(())
}

#[test]
fn disabled_tracking_and_protection_allow_only_clean_manuscripts() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    for value in ["0", "off", "false"] {
        let settings = format!(
            r#"<w:settings xmlns:w="{W}"><w:trackRevisions w:val="{value}"/><w:documentProtection w:edit="readOnly" w:enforcement="{value}"/></w:settings>"#
        );
        let extra = [("word/settings.xml", settings.as_str())];
        draft(&path, &paragraph("[[cite:B]]"), &extra)?;
        Draft::open(&path)?.bind(&library()?)?.verify()?;
        let changed = format!("<w:p><w:ins/></w:p>{}", paragraph("[[cite:B]]"));
        draft(&path, &changed, &extra)?;
        assert!(matches!(Draft::open(&path), Err(Error::Unsupported)));
    }
    for option in [
        "<w:trackRevisions/>",
        "<w:trackRevisions w:val='1'/>",
        "<w:trackRevisions w:val='invalid'/>",
        "<w:documentProtection w:edit='readOnly' w:enforcement='true'/>",
        "<w:documentProtection w:val='false'/>",
    ] {
        let settings = format!(r#"<w:settings xmlns:w="{W}">{option}</w:settings>"#);
        draft(
            &path,
            &paragraph("[[cite:B]]"),
            &[("word/settings.xml", &settings)],
        )?;
        assert!(
            matches!(Draft::preview(&path), Err(Error::Unsupported)),
            "{option}"
        );
    }
    Ok(())
}

#[test]
fn tracked_cell_changes_cannot_be_bound_as_ordinary_table_text() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    for change in ["cellIns", "cellDel", "cellMerge"] {
        let body = format!(
            r#"<w:tbl><w:tr><w:tc><w:tcPr><w:{change} w:id="1" w:author="Author"/></w:tcPr>{}</w:tc></w:tr></w:tbl>"#,
            paragraph("[[cite:B]]")
        );
        draft(&path, &body, &[])?;
        assert!(
            matches!(Draft::preview(&path), Err(Error::Unsupported)),
            "{change}"
        );
    }
    Ok(())
}

#[test]
fn rejects_mixed_markers_hidden_by_revisions_or_noneditable_document_stories() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    for unsafe_part in [
        "<w:p><w:del><w:r><w:delText>old</w:delText></w:r></w:del></w:p>",
        "<w:p><w:r><w:rPr><w:rPrChange/></w:rPr><w:t>old</w:t></w:r></w:p>",
        "<w:p><w:r><w:t>[[cite:</w:t></w:r><w:bookmarkStart w:id=\"0\"/><w:r><w:t>B]]</w:t></w:r></w:p>",
        "<w:txbxContent><w:p><w:r><w:t>[[cite:B]]</w:t></w:r></w:p></w:txbxContent>",
        "<w:sdt><w:sdtContent><w:p><w:r><w:t>[[cite:B]]</w:t></w:r></w:p></w:sdtContent></w:sdt>",
    ] {
        draft(
            &path,
            &format!("{}{unsafe_part}", paragraph("[[cite:Alias-A]]")),
            &[],
        )?;
        assert!(
            matches!(Draft::open(&path), Err(Error::Unsupported)),
            "{unsafe_part}"
        );
    }
    Ok(())
}

#[test]
fn inherited_visibility_is_checked_for_every_fragment_and_default_style() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let hidden =
        r#"<w:style w:type="character" w:styleId="Private"><w:rPr><w:vanish/></w:rPr></w:style>"#;
    let derived =
        r#"<w:style w:type="character" w:styleId="Child"><w:basedOn w:val="Private"/></w:style>"#;
    let plain = paragraph("[[cite:B]]");
    let split = r#"<w:p><w:r><w:t>[[cite:</w:t></w:r><w:r><w:rPr><w:rStyle w:val="Child"/></w:rPr><w:t>B]]</w:t></w:r></w:p>"#;
    let styled =
        r#"<w:p><w:pPr><w:pStyle w:val="Child"/></w:pPr><w:r><w:t>[[cite:B]]</w:t></w:r></w:p>"#;
    let table = r#"<w:tbl><w:tblPr><w:tblStyle w:val="Child"/></w:tblPr><w:tr><w:tc><w:p><w:r><w:t>[[cite:B]]</w:t></w:r></w:p></w:tc></w:tr></w:tbl>"#;
    let defaults = r#"<w:docDefaults><w:rPrDefault><w:rPr><w:webHidden/></w:rPr></w:rPrDefault></w:docDefaults>"#;
    let mut styles = format!("{derived}{hidden}");
    for (scope, body) in [
        ("character", split),
        ("paragraph", styled),
        ("table", table),
    ] {
        let markup = format!(
            r#"<w:styles xmlns:w="{W}">{}</w:styles>"#,
            styles.replace("character", scope)
        );
        draft(&path, body, &[("word/styles.xml", &markup)])?;
        assert!(
            matches!(Draft::open(&path), Err(Error::Unsupported)),
            "{scope}"
        );
        draft(&path, &plain, &[("word/styles.xml", &markup)])?;
        assert_eq!(Draft::open(&path)?.sites().len(), 1);
    }
    styles = styles.replace("w:styleId=\"Child\"", "w:styleId=\"Child\" w:default=\"1\"");
    for properties in [&styles, defaults] {
        let markup = format!(r#"<w:styles xmlns:w="{W}">{properties}</w:styles>"#);
        draft(&path, &plain, &[("word/styles.xml", &markup)])?;
        assert!(matches!(Draft::open(&path), Err(Error::Unsupported)));
    }
    Ok(())
}

#[test]
fn cyclic_styles_terminate_and_a_hidden_ancestor_is_never_ignored() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.docx");
    let body =
        r#"<w:p><w:r><w:rPr><w:rStyle w:val="S0"/></w:rPr><w:t>[[cite:B]]</w:t></w:r></w:p>"#;
    let mut markup = format!(r#"<w:styles xmlns:w="{W}">"#);
    for i in 0..300 {
        markup.push_str(&format!(
            r#"<w:style w:styleId="S{i}"><w:basedOn w:val="S{}"/></w:style>"#,
            i + 1
        ));
    }
    for flag in ["off", "on"] {
        let xml = format!(
            r#"{markup}<w:style w:styleId="S300"><w:basedOn w:val="S0"/><w:rPr><w:specVanish w:val="{flag}"/></w:rPr></w:style></w:styles>"#
        );
        draft(&path, body, &[("word/stylesWithEffects.xml", &xml)])?;
        assert_eq!(Draft::open(&path).is_err(), flag == "on");
    }
    Ok(())
}
