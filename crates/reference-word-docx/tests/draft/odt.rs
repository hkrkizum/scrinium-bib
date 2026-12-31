//! Keep the original document authoritative even when Writer splits markers.
use super::*;
use reference_word_docx::{Document, Rendered, Run, review::Review};
use std::io::{Cursor, Read};
use zip::ZipArchive;

const MIME: &str = "application/vnd.oasis.opendocument.text";
const XML: &str = "content.xml";
const O: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const T: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const S: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
const M: &str = "urn:oasis:names:tc:opendocument:xmlns:manifest:1.0";

pub(super) fn odt(path: &Path, body: &str, extra: &[(&str, &str)]) -> Test {
    let mut zip = ZipWriter::new(fs::File::create(path)?);
    let cached = if extra
        .iter()
        .any(|(name, _)| *name == "Thumbnails/thumbnail.png")
    {
        r#"<m:file-entry m:full-path="Thumbnails/thumbnail.png" m:media-type="image/png"/>"#
    } else {
        ""
    };
    let manifest = format!(
        r#"<m:manifest xmlns:m="{M}"><m:file-entry m:full-path="/" m:media-type="{MIME}"/><m:file-entry m:full-path="{XML}" m:media-type="text/xml"/>{cached}</m:manifest>"#
    );
    let doc = format!(
        r#"<a:document-content xmlns:a="{O}" xmlns:t="{T}" xmlns:s="{S}"><a:automatic-styles/><a:body><a:text>{body}</a:text></a:body></a:document-content>"#
    );
    for &(name, value) in [
        ("META-INF/manifest.xml", manifest.as_str()),
        ("mimetype", MIME),
        (XML, doc.as_str()),
        ("Pictures/logo.png", "media bytes"),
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

#[test]
fn odt_automatic_reflow_preserves_citations() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    let hint = "<t:soft-page-break/>";
    odt(
        &path,
        &format!("<t:p>See [[cite:Ali{hint}as-A]].</t:p>"),
        &[],
    )?;
    check_reflow(&path, XML, hint)
}

#[test]
fn odt_reads_split_spans_and_projects_csl_results_without_converting_the_package() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.ODT");
    let target = dir.path().join("formatted.odt");
    let docx = dir.path().join("wrong.docx");
    let body = r#"<t:h>Title</t:h><t:p>&#x8ad6;&amp; [<t:span>[cite:Alias-</t:span>A]] [[cite:B]] [[cite:Alias-A]]</t:p><t:p>Outside &amp; intact.</t:p>"#;
    odt(&path, body, &[("unrelated.xml", "<untouched/>")])?;
    let original = fs::read(&path)?;
    let (draft, lines) = Draft::preview(&path)?;
    assert_eq!(lines.len(), 3);
    assert_eq!(
        lines[1].text,
        "\u{8ad6}& [[cite:Alias-A]] [[cite:B]] [[cite:Alias-A]]"
    );
    assert_eq!(lines[1].sites[0], (5..21, 0));
    assert_eq!(draft.sites().len(), 3);
    let bound = draft.bind(&binding::library()?)?;
    bound.verify_for_formatting()?;
    let review = Review::read(bound.inventory())?;
    assert_eq!(review.references.len(), 2);
    let catalog = reference_citation::catalog::Catalog::open(dir.path().join("styles"))?;
    let layout = review.render(&catalog.resolve(binding::NLM)?, "en-US")?;
    let results = &layout.rendered;
    assert_eq!(results.bibliography.len(), 2);
    assert_eq!(results.citations[0], results.citations[2]);
    let bytes = bound.submission_bytes(results)?;
    assert_eq!(bytes.get(38..38 + MIME.len()), Some(MIME.as_bytes()));
    bound.submission_rendered_copy(&target, results)?;
    let output = binding::part(&target, XML)?;
    assert!(!output.contains("[[cite:") && !output.contains("private"));
    assert!(output.contains("<t:p>Outside &amp; intact.</t:p>"));
    assert_eq!(binding::part(&target, "Pictures/logo.png")?, "media bytes");
    assert_eq!(binding::part(&target, "unrelated.xml")?, "<untouched/>");
    let mut preview = String::new();
    ZipArchive::new(Cursor::new(bytes))?
        .by_name(XML)?
        .read_to_string(&mut preview)?;
    assert_eq!(preview, output);
    assert!(Draft::open(&target)?.sites().is_empty());
    assert_eq!(
        bound.submission_rendered_copy(&target, results),
        Err(Error::Destination)
    );
    assert!(bound.word_rendered_copy(&docx, results).is_err());
    assert!(bound.csl_copy(&docx, results, "snapshot").is_err());
    assert!(bound.submission_rendered_copy(&docx, results).is_err());
    assert!(!docx.exists());
    assert_eq!(fs::read(&path)?, original);
    Ok(())
}

#[test]
fn odt_keeps_locator_syntax_shared_and_refuses_partial_publication() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    odt(
        &path,
        "<t:p>[[cite:B,<t:s/>pp. 3-5]] [[cite:B; Alias-A]] [[cite:]] [[cite:a</t:p>",
        &[],
    )?;
    let (draft, lines) = Draft::preview(&path)?;
    assert_eq!(draft.sites()[0].page.as_deref(), Some("3-5"));
    assert_eq!(draft.sites()[1].keys, ["B", "Alias-A"]);
    assert_eq!(lines[0].issues.len(), 2);
    assert!(Draft::open(&path).is_err());
    let proof = draft.proof();
    assert_eq!(
        proof.read()?.get(38..38 + MIME.len()),
        Some(MIME.as_bytes())
    );
    assert!(draft.bind(&binding::library()?).is_err());
    odt(&path, "<t:p>[[cite:B]]</t:p>", &[])?;
    assert_eq!(proof.read(), Err(Error::Changed));
    Ok(())
}

#[test]
fn odt_preserves_rich_runs_and_checks_publish_guards_and_source_hashes() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    let dest = dir.path().join("copy.odt");
    odt(&path, "<t:p>[[cite:B]]</t:p>", &[])?;
    let results = Rendered {
        citations: vec![vec![Run {
            text: "1".into(),
            superscript: true,
            ..Run::default()
        }]],
        bibliography: vec![vec![Run {
            text: "A & B <C>".into(),
            italic: true,
            ..Run::default()
        }]],
    };
    let doc = Draft::open(&path)?.bind(&binding::library()?)?;
    doc.submission_rendered_copy(&dest, &results)?;
    let text = binding::part(&dest, XML)?;
    assert!(
        text.contains("A &amp; B &lt;C&gt;") && text.contains("italic") && text.contains("super")
    );
    let dest = dir.path().join("unpublished.odt");
    assert!(
        doc.submission_rendered_copy(&dest, &Rendered::default())
            .is_err()
    );
    let guarded = Draft::open(&path)?
        .bind(&binding::library()?)?
        .with_publish_guard(|| false);
    assert_eq!(
        guarded.submission_rendered_copy(&dest, &results),
        Err(Error::Changed)
    );
    odt(&path, "<t:p>Different</t:p>", &[])?;
    assert_eq!(doc.submission_bytes(&results), Err(Error::Changed));
    assert_eq!(
        doc.submission_rendered_copy(&dest, &results),
        Err(Error::Changed)
    );
    assert!(!dest.exists());
    Ok(())
}

#[test]
fn odt_refuses_unsafe_archives_and_foreign_or_ambiguous_citation_owners() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    for (name, text) in [
        ("../other", "value"),
        ("Basic/Standard/module.xml", "<module/>"),
        ("META-INF/documentsignatures.xml", "<signature/>"),
        (
            "styles.xml",
            r#"<s xmlns:t="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><t:p>[[cite:B]]</t:p></s>"#,
        ),
    ] {
        odt(&path, "<t:p>[[cite:B]]</t:p>", &[(name, text)])?;
        assert!(Document::open(&path).is_err(), "{name}");
    }
    for body in [
        "<t:p>[[cite:B<t:line-break/>]]</t:p>",
        "<t:p><t:a>[[cite:B]]</t:a></t:p>",
        "<t:p><t:reference-mark-start t:name='scrinium-cite-1'/>1<t:reference-mark-end t:name='scrinium-cite-1'/></t:p>",
        "<t:p><t:bibliography-mark>Other</t:bibliography-mark></t:p>",
        "<t:p><t:hidden-text>[[cite:B]]</t:hidden-text></t:p>",
        "<t:section t:display='none'><t:p>[[cite:B]]</t:p></t:section>",
        "<t:tracked-changes/><t:p>[[cite:B]]</t:p>",
        "<t:p><t:note><t:note-body><t:p>[[cite:B]]</t:p></t:note-body></t:note></t:p>",
        "<a:scripts><a:script/></a:scripts><t:p>[[cite:B]]</t:p>",
    ] {
        odt(&path, body, &[])?;
        assert!(Draft::open(&path).is_err(), "{body}");
    }
    draft(&path, &paragraph("[[cite:B]]"), &[])?;
    assert!(Document::open(&path).is_err());
    Ok(())
}

#[test]
fn odt_does_not_publish_stale_writer_thumbnails_of_the_raw_manuscript() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    let thumbnail = "Thumbnails/thumbnail.png";
    odt(&path, "<t:p>[[cite:B]]</t:p>", &[(thumbnail, "private")])?;
    let doc = Draft::open(&path)?.bind(&binding::library()?)?;
    let rendered = Rendered {
        citations: vec![vec![Run {
            text: "1".into(),
            ..Run::default()
        }]],
        bibliography: vec![],
    };
    let dest = dir.path().join("submission.odt");
    doc.submission_rendered_copy(&dest, &rendered)?;
    assert!(!binding::part(&dest, "META-INF/manifest.xml")?.contains(thumbnail));
    assert!(binding::part(&dest, thumbnail).is_err());
    assert_eq!(binding::part(&path, thumbnail)?, "private");
    Ok(())
}

#[test]
fn odt_rejects_unscanned_locations_dangerous_links_and_unbounded_spacing() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    for markup in [
        "<t:variable-decls>[[cite:B]]</t:variable-decls>",
        "<t:variable-decls>[<t:span>[cite:B]]</t:span></t:variable-decls>",
        "<t:p><t:s t:c='500000000'/></t:p>",
        "<t:p><t:a xmlns:x='http://www.w3.org/1999/xlink' x:href='file:///tmp/private'>Link</t:a></t:p>",
        "<t:p><t:span t:display='none'>[[cite:B]]</t:span></t:p>",
    ] {
        odt(&path, &format!("<t:p>[[cite:B]]</t:p>{markup}"), &[])?;
        assert!(Draft::preview(&path).is_err(), "{markup}");
    }
    Ok(())
}

#[test]
fn odt_reading_skips_annotations_drawings_and_notes_without_losing_body_offsets() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    let annotation = r#"<a:annotation xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:creator>private author</dc:creator><dc:date>2026-01-01</dc:date><t:p>private review</t:p></a:annotation>"#;
    let image = r#"<d:frame xmlns:d="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"><svg:title>image title</svg:title><svg:desc>long description</svg:desc><d:image><a:binary-data>QUJD</a:binary-data></d:image></d:frame>"#;
    let note = "<t:note><t:note-citation>42</t:note-citation><t:note-body><t:p>footnote</t:p></t:note-body></t:note>";
    let body = format!(
        r#"<t:p>Before{annotation} and <t:a>after</t:a>{image}{note} <t:bookmark-start t:name="ordinary"/>[[cite:B]]<t:bookmark-end t:name="ordinary"/> end</t:p>"#
    );
    odt(&path, &body, &[])?;
    let (draft, lines) = Draft::preview(&path)?;
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].text, "Before and after [[cite:B]] end");
    assert_eq!(lines[0].sites, [(17..27, 0)]);
    let dest = dir.path().join("copy.odt");
    draft.bind(&binding::library()?)?.submission_rendered_copy(
        &dest,
        &Rendered {
            citations: vec![vec![Run {
                text: "(1)".into(),
                ..Run::default()
            }]],
            bibliography: vec![],
        },
    )?;
    let output = binding::part(&dest, XML)?;
    for unchanged in [annotation, image, note] {
        assert!(output.contains(unchanged));
    }
    assert!(output.contains(
        r#"<t:bookmark-start t:name="ordinary"/>(1)<t:bookmark-end t:name="ordinary"/> end"#
    ));
    Ok(())
}

#[test]
fn odt_metadata_markers_and_repeated_table_citations_are_never_visible_or_bound() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    for part in [
        "<t:p><a:annotation><s:creator>[[cite:B]]</s:creator></a:annotation></t:p>",
        "<t:p><a:annotation><s:creator>[<t:span>[cite:B]]</t:span></s:creator></a:annotation></t:p>",
        "<t:p><a:annotation><t:p>[<t:span>[cite:B]]</t:span></t:p></a:annotation></t:p>",
        "<t:p><s:frame><s:title>[</s:title><s:desc>[cite:B]]</s:desc></s:frame></t:p>",
        "<x:table-row x:number-rows-repeated='3'><x:table-cell><t:p>[[cite:B]]</t:p></x:table-cell></x:table-row>",
        "<x:table-row><x:table-cell x:number-columns-repeated='2'><t:p>[[cite:B]]</t:p></x:table-cell></x:table-row>",
    ] {
        let body = if part.starts_with("<x:table-row") {
            format!(
                r#"<x:table xmlns:x="urn:oasis:names:tc:opendocument:xmlns:table:1.0">{part}</x:table>"#
            )
        } else {
            part.to_owned()
        };
        odt(&path, &body, &[])?;
        assert!(
            matches!(Draft::preview(&path), Err(Error::Unsupported)),
            "{part}"
        );
    }
    Ok(())
}

#[test]
fn odt_markers_may_not_cross_annotations_or_bookmarks() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    for item in [
        "<a:annotation><s:creator>private author</s:creator></a:annotation>",
        "<t:bookmark t:name='ordinary'/>",
        "<!-- review -->",
    ] {
        odt(
            &path,
            &format!("<t:p>[{item}[cite:B]] after [[cite:B]]</t:p>"),
            &[],
        )?;
        let (draft, lines) = Draft::preview(&path)?;
        assert_eq!(lines[0].text, "[[cite:B]] after [[cite:B]]");
        assert_eq!(lines[0].issues.len(), 1);
        assert_eq!(lines[0].issues[0], 0..10);
        assert_eq!(lines[0].sites, [(17..27, 0)]);
        assert!(draft.bind(&binding::library()?).is_err());
        assert!(Draft::open(&path).is_err());
    }
    Ok(())
}

#[test]
fn odt_hidden_or_filtered_table_rows_cannot_generate_a_bibliography_entry() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    for (group, row) in [
        ("", "x:visibility='collapse'"),
        ("", "x:visibility='filter'"),
        ("x:display='false'", ""),
    ] {
        let body = format!(
            r#"<x:table xmlns:x="urn:oasis:names:tc:opendocument:xmlns:table:1.0"><x:table-row-group {group}><x:table-row {row}><x:table-cell><t:p>[[cite:B]]</t:p></x:table-cell></x:table-row></x:table-row-group></x:table>"#
        );
        odt(&path, &body, &[])?;
        assert!(
            matches!(Draft::preview(&path), Err(Error::Unsupported)),
            "{group} {row}"
        );
    }
    Ok(())
}

#[test]
fn odt_citations_only_belong_to_ordinary_unprotected_table_cells() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    let table = |outer: &str, cell: &str| {
        format!(
            r#"<x:table xmlns:x="urn:oasis:names:tc:opendocument:xmlns:table:1.0" {outer}><x:table-row><x:table-cell {cell}><t:p>[[cite:B]]</t:p></x:table-cell></x:table-row></x:table>"#
        )
    };
    for (outer, cell) in [
        ("", "x:formula='of:=1+1'"),
        ("", "a:string-value='[[cite:B]]'"),
        ("", "a:value='1'"),
        ("", "a:boolean-value='true'"),
        ("", "a:date-value='2024-01-01'"),
        ("", "a:time-value='PT1H'"),
        ("", "a:value-type='float'"),
        ("", "x:protected='1'"),
        ("x:protected='true'", "x:protected='false'"),
    ] {
        odt(&path, &table(outer, cell), &[])?;
        assert!(
            matches!(Draft::preview(&path), Err(Error::Unsupported)),
            "{outer} {cell}"
        );
    }
    odt(
        &path,
        &table("x:protected='false'", "a:value-type='string'"),
        &[],
    )?;
    assert_eq!(Draft::open(&path)?.sites()[0].keys, ["B"]);
    Ok(())
}

#[test]
fn odt_checks_only_selected_markers_in_split_metadata_and_visible_text() -> Test {
    use reference_word_docx::draft::Syntax;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    let syntax = Syntax::Custom {
        open: "{{ref:".into(),
        close: "}}".into(),
    };
    let body = "<t:p>[@somthing-comment] {<t:span>{re</t:span>f:B}<t:span>}</t:span> [[cite:Alias-A]]</t:p>";
    odt(&path, body, &[("styles.xml", "<s>[@B]</s>")])?;
    let (preview, lines) = Draft::preview_with(&path, &syntax)?;
    assert_eq!(preview.sites().len(), 1);
    assert_eq!(preview.sites()[0].text, "{{ref:B}}");
    let snapshot = Document::open_with(&path, &syntax)?;
    assert_eq!(Draft::from_document(snapshot)?.sites(), preview.sites());
    assert_eq!(&lines[0].text[lines[0].sites[0].0.clone()], "{{ref:B}}");
    assert!(Draft::preview_with(&path, &Syntax::Pandoc).is_err());
    let bound = preview.bind(&binding::library()?)?;
    let out = dir.path().join("out.odt");
    bound.submission_rendered_copy(
        &out,
        &Rendered {
            citations: vec![vec![Run {
                text: "(1)".into(),
                ..Run::default()
            }]],
            bibliography: vec![],
        },
    )?;
    assert_eq!(
        Draft::preview(&out)?.1[0].text,
        "[@somthing-comment] (1) [[cite:Alias-A]]"
    );
    for hidden in ["<s>{<x>{</x>r<x>e</x>f:B}}</s>", "<s>{{ref:</s>"] {
        odt(&path, body, &[("styles.xml", hidden)])?;
        assert!(Draft::preview_with(&path, &syntax).is_err());
        assert!(Draft::open_with(&path, &syntax).is_err());
        assert_eq!(Draft::open(&path)?.sites()[0].keys, ["Alias-A"]);
    }
    Ok(())
}

#[test]
fn odt_explicit_spaces_and_tabs_preserve_offsets_and_order_after_publication() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("spaced.odt");
    let dest = dir.path().join("formatted.odt");
    let gap = r#"<t:s t:c="3"/><t:tab/>"#;
    odt(
        &path,
        &format!("<t:p>&#x8ad6;{gap}[[cite:B]]{gap}[[cite:Alias-A]]</t:p>"),
        &[],
    )?;
    let (draft, lines) = Draft::preview(&path)?;
    assert_eq!(
        lines[0].text,
        "\u{8ad6}   \t[[cite:B]]   \t[[cite:Alias-A]]"
    );
    assert_eq!(lines[0].sites, [(7..17, 0), (21..37, 1)]);
    let bound = draft.bind(&binding::library()?)?;
    let review = Review::read(bound.inventory())?;
    let catalog = reference_citation::catalog::Catalog::open(dir.path().join("styles"))?;
    let layout = review.render(&catalog.resolve(binding::NLM)?, "en-US")?;
    bound.submission_rendered_copy(&dest, &layout.rendered)?;
    assert_eq!(binding::part(&dest, XML)?.matches(gap).count(), 2);
    let (_, lines) = Draft::preview(&dest)?;
    assert_eq!(lines[0].text, "\u{8ad6}   \t(1)   \t(2)");
    Ok(())
}

#[test]
fn odt_approved_aliases_keep_one_work_and_two_positions() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("draft.odt");
    let aliases = std::collections::HashMap::from([("Old".into(), "Alias-A".into())]);
    let catalog = reference_citation::catalog::Catalog::open(dir.path().join("styles"))?;
    let style = catalog.resolve(binding::NLM)?;
    for second in ["Old", "Alias-A"] {
        let body = format!("<t:p>[[cite:Old]] [[cite:{second}]]</t:p>");
        odt(&path, &body, &[])?;
        let doc = Draft::open(&path)?.bind_with_aliases(&binding::library()?, &aliases)?;
        let review = Review::read(doc.inventory())?;
        assert_eq!(review.references.len(), 1);
        let rendered = review.render(&style, "en-US")?.rendered;
        assert_eq!(rendered.bibliography.len(), 1);
        assert_eq!(rendered.citations.len(), 2);
        assert_eq!(rendered.citations[0], rendered.citations[1]);
    }
    Ok(())
}

#[test]
fn odt_grouped_pages_stay_attached_to_individual_works() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("group.odt");
    let output = dir.path().join("formatted.odt");
    let catalog = reference_citation::catalog::Catalog::open(dir.path().join("styles"))?;
    let style = catalog.resolve("http://www.zotero.org/styles/apa")?;
    odt(
        &path,
        "<t:p>[[cite:Alias-A, p. 123; B, pp. 456-459]]</t:p>",
        &[],
    )?;
    let doc = Draft::open(&path)?.bind(&binding::library()?)?;
    let layout = Review::read(doc.inventory())?.render(&style, "en-US")?;
    doc.submission_rendered_copy(&output, &layout.rendered)?;
    let displayed = Draft::preview(&output)?.1.remove(0).text;
    assert!(
        displayed.contains("123") && displayed.contains("456") && displayed.contains("459"),
        "{displayed}"
    );
    Ok(())
}

#[test]
fn odt_privacy_flags_distinguish_first_and_last_author_and_custom_metadata() -> Test {
    use reference_word_docx::PrivacyField::*;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("source.odt");
    let meta = format!(
        r#"<o:document-meta xmlns:o="{O}" xmlns:m="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/"><o:meta><m:initial-creator>Private Alice</m:initial-creator><dc:creator>Private Bob</dc:creator><m:user-defined m:name="Department">Private dept</m:user-defined><m:user-defined m:name="Company">Private office</m:user-defined></o:meta></o:document-meta>"#
    );
    odt(
        &path,
        "<t:p>[[cite:Alias-A]]</t:p>",
        &[("meta.xml", &meta), ("Thumbnails/thumbnail.png", "image")],
    )?;
    let bound = Draft::open(&path)?.bind(&binding::library()?)?;
    assert_eq!(
        bound.privacy_fields()?,
        vec![Creator, LastEditor, Company, CustomProperty, Thumbnail]
    );
    Ok(())
}

#[test]
fn odt_keeps_affixes_on_one_citation_and_disambiguates_years_before_suppression() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("author.odt");
    let output = dir.path().join("submission.odt");
    let catalog = reference_citation::catalog::Catalog::open(dir.path().join("styles"))?;
    let style = catalog.resolve("http://www.zotero.org/styles/apa")?;
    odt(
        &path,
        "<t:p>[[cite:B, sec. 2.1 | suppress-author | prefix=see | suffix=here]] [[cite:Alias-A, chap. 3]]</t:p>",
        &[],
    )?;
    let before = fs::read(&path)?;
    let doc = Draft::open(&path)?.bind(&binding::library()?)?;
    let layout = Review::read(doc.inventory())?.render(&style, "en-US")?;
    doc.submission_rendered_copy(&output, &layout.rendered)?;
    let displayed = Draft::preview(&output)?.1.remove(0).text;
    assert_eq!(
        displayed,
        "see (2020a, Section 2.1) here (Rowan, 2020b, Chapter 3)"
    );
    assert_eq!(fs::read(&path)?, before);
    Ok(())
}
