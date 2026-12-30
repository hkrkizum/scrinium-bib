use reference_citation::catalog::Catalog;
use reference_domain::{Author, Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind};
use reference_word::{
    field::Citation,
    protocol::{Options, Work},
};
use reference_word_docx::{
    Field, Inventory, Run,
    review::{Issue, Review},
};

type Test = Result<(), Box<dyn std::error::Error>>;
const NUMBER: &str = "http://www.zotero.org/styles/nlm-citation-sequence";
const AUTHOR: &str = "http://www.zotero.org/styles/apa";

fn data() -> Result<Inventory, &'static str> {
    let mut doc = Inventory::default();
    for (id, tag, title) in [(1, "A", "Atlas"), (2, "B", "Birds"), (3, "C", "Unused")] {
        let r = Reference {
            id: ReferenceId(id),
            citation_key: CitationKey::new("internal").ok_or("invalid")?,
            bibliography: Bibliography {
                kind: ReferenceKind::JournalArticle,
                title: title.into(),
                authors: vec![Author::Person {
                    family: "Rowan".into(),
                    given: "Avery".into(),
                }],
                year: Some(2025),
                container_title: Some("Test Review".into()),
                doi: None,
                pmid: None,
                abstract_text: Some("private".into()),
                metadata: vec![],
            },
        };
        let w = Work::new("1234567890abcdef1234567890abcdef", &r)?;
        doc.sources
            .push(w.source_xml(tag, None).map_err(|_| "invalid")?);
    }
    for tag in ["B", "A", "B"] {
        doc.citations.push(Field {
            code: format!("CITATION {tag}"),
            tags: vec![tag.into()],
            text: "old".into(),
            locked: false,
        });
    }
    Ok(doc)
}
fn text(r: &[Run]) -> String {
    r.iter().map(|s| s.text.as_str()).collect()
}

fn manuscript(path: &std::path::Path, odt: bool) -> Test {
    use std::io::Write;
    use zip::{ZipWriter, write::SimpleFileOptions};
    let entries = if odt {
        [
            ("mimetype", "application/vnd.oasis.opendocument.text"),
            (
                "META-INF/manifest.xml",
                r#"<m:manifest xmlns:m="urn:oasis:names:tc:opendocument:xmlns:manifest:1.0"><m:file-entry m:full-path="/" m:media-type="application/vnd.oasis.opendocument.text"/><m:file-entry m:full-path="content.xml" m:media-type="text/xml"/></m:manifest>"#,
            ),
            (
                "content.xml",
                r#"<o:document-content xmlns:o="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:t="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><o:body><o:text><t:p>[[cite:A]]</t:p></o:text></o:body></o:document-content>"#,
            ),
        ]
    } else {
        [
            (
                "[Content_Types].xml",
                r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="xml" ContentType="application/xml"/><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#,
            ),
            (
                "_rels/.rels",
                r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#,
            ),
            (
                "word/document.xml",
                r#"<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body><w:p><w:r><w:t>[[cite:A]]</w:t></w:r></w:p></w:body></w:document>"#,
            ),
        ]
    };
    let mut writer = ZipWriter::new(std::fs::File::create_new(path)?);
    for (name, data) in entries {
        writer.start_file(name, SimpleFileOptions::default())?;
        writer.write_all(data.as_bytes())?;
    }
    writer.finish()?;
    Ok(())
}

#[test]
fn binding_preserves_the_publication_guard_and_file_type_of_both_formats() -> Test {
    use reference_word_docx::{Document, Error, draft::Draft};
    use std::fs;
    let dir = tempfile::tempdir()?;
    let style = Catalog::open(dir.path().join("styles"))?.resolve(AUTHOR)?;
    let work = Work::new(&"a".repeat(32), &Review::read(&data()?)?.references[0])?;
    let works = std::collections::HashMap::from([("A".into(), work)]);
    for (odt, name, wrong) in [(true, "draft.ODT", "docx"), (false, "draft.DOCX", "odt")] {
        let source = dir.path().join(name);
        let target = dir.path().join(format!("copy-{name}"));
        manuscript(&source, odt)?;
        let original = fs::read(&source)?;
        let input = Document::open(&source)?.with_publish_guard(|| false);
        let doc = Draft::from_document(input)?.bind(&works)?;
        let layout = Review::read(doc.inventory())?.render(&style, "en-US")?;
        for invalid in [&source, &target.with_extension(wrong)] {
            assert_eq!(
                doc.submission_rendered_copy(invalid, &layout.rendered),
                Err(Error::Destination)
            );
        }
        assert_eq!(
            doc.submission_rendered_copy(&target, &layout.rendered),
            Err(Error::Changed),
            "{name}"
        );
        assert_eq!(doc.submission_bytes(&layout.rendered), Err(Error::Changed));
        assert!(!target.exists());
        assert_eq!(fs::read(&source)?, original);
    }
    Ok(())
}

#[test]
fn doi_and_publisher_url_survive_docx_and_odt_reviews_and_managed_reopening() -> Test {
    use reference_domain::MetadataField;
    use reference_word_docx::{Document, draft::Draft};
    let dir = tempfile::tempdir()?;
    let style = Catalog::open(dir.path().join("styles"))?.resolve(AUTHOR)?;
    let mut reference = Review::read(&data()?)?.references.remove(0);
    reference.bibliography.doi = Some("10.1234/atlas".into());
    reference.bibliography.abstract_text = Some("private".into());
    let url = "https://example.org/atlas";
    for (name, value) in [("url", url), ("notes", "private")] {
        reference.bibliography.metadata.push(MetadataField {
            name: name.into(),
            value: value.into(),
            author: None,
        });
    }
    let work = Work::new(&"a".repeat(32), &reference)?;
    let works = std::collections::HashMap::from([("A".into(), work)]);
    for (odt, name) in [(true, "draft.odt"), (false, "draft.docx")] {
        let path = dir.path().join(name);
        manuscript(&path, odt)?;
        let doc = Draft::open(&path)?.bind(&works)?;
        let review = Review::read(doc.inventory())?;
        let record = &review.references[0].bibliography;
        assert_eq!(record.doi.as_deref(), Some("10.1234/atlas"), "{name}");
        assert!(
            record
                .metadata
                .iter()
                .any(|f| f.name == "url" && f.value == url)
        );
        let layout = review.render(&style, "en-US")?;
        assert!(text(&layout.rendered.bibliography[0]).contains("10.1234/atlas"));
        assert!(!layout.snapshot.contains("private"));
        if odt {
            let output = dir.path().join("formatted.odt");
            doc.submission_rendered_copy(&output, &layout.rendered)?;
            let (_, lines) = Draft::preview(&output)?;
            assert!(lines.iter().any(|p| p.text.contains("10.1234/atlas")));
        } else {
            let csl = dir.path().join("csl.docx");
            let native = dir.path().join("native.docx");
            doc.csl_copy(&csl, &layout.rendered, &layout.snapshot)?;
            doc.word_rendered_copy(&native, &layout.rendered)?;
            for output in [csl, native] {
                let opened = Document::open(&output)?;
                opened.verify_for_formatting()?;
                let saved = Review::read(opened.inventory())?;
                assert_eq!(saved.references, review.references);
                assert_eq!(saved.render(&style, "en-US")?.rendered, layout.rendered);
            }
        }
    }
    Ok(())
}

#[test]
fn render_in_document_order_and_recompute_after_moves_and_deletions() -> Test {
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path())?;
    let number = catalog.resolve(NUMBER)?;
    let author = catalog.resolve(AUTHOR)?;
    let mut doc = data()?;
    let review = Review::read(&doc)?;
    let layout = review.render(&number, "en-US")?;
    let result = &layout.rendered;
    assert_eq!(result.citations[0], result.citations[2]);
    assert!(text(&result.citations[0]).contains('1'));
    assert!(text(&result.bibliography[0]).contains("Birds"));
    assert_eq!(result.bibliography.len(), 2);
    let apa = review.render(&author, "en-US")?;
    for year in ["2025a", "2025b"] {
        assert!(
            apa.rendered
                .citations
                .iter()
                .any(|r| text(r).contains(year))
        );
        assert!(
            apa.rendered
                .bibliography
                .iter()
                .any(|r| text(r).contains(year))
        );
    }
    doc.citations.swap(0, 1);
    let moved = Review::read(&doc)?.render(&number, "en-US")?;
    assert!(text(&moved.rendered.bibliography[0]).contains("Atlas"));
    doc.citations.remove(0);
    let one = Review::read(&doc)?.render(&author, "en-US")?;
    assert!(!text(&one.rendered.citations[0]).contains("2025a"));
    assert_eq!(one.rendered.bibliography.len(), 1);
    Ok(())
}

#[test]
fn native_suppress_author_switch_requires_a_single_supported_citation() -> Test {
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path())?;
    let apa = catalog.resolve(AUTHOR)?;
    let numeric = catalog.resolve(NUMBER)?;
    let mut doc = data()?;
    doc.citations[0].code = r"CITATION B \n".into();
    let review = Review::read(&doc)?;
    let output = review.render(&apa, "en-US")?;
    assert!(!text(&output.rendered.citations[0]).contains("Rowan"));
    assert!(text(&output.rendered.citations[2]).contains("Rowan"));
    assert!(matches!(
        review.render(&numeric, "en-US"),
        Err(Issue::Suppressed)
    ));
    doc.citations[0].tags.push("A".into());
    doc.citations[0].code = r"CITATION B \m A \n".into();
    assert!(matches!(
        Review::read(&doc)?.render(&apa, "en-US"),
        Err(Issue::Suppressed)
    ));
    Ok(())
}

#[test]
fn local_modifiers_do_not_leak_and_unsupported_switches_block_formatting() -> Test {
    let dir = tempfile::tempdir()?;
    let style = Catalog::open(dir.path())?.resolve(AUTHOR)?;
    let mut doc = data()?;
    let options = Options {
        page: "312".into(),
        prefix: "see ".into(),
        suffix: " here".into(),
        ..Default::default()
    };
    doc.citations[0].code = Citation::new(vec!["B".into()], options.clone())
        .map_err(|_| "code")?
        .code();
    let r = Review::read(&doc)?.render(&style, "en-US")?.rendered;
    let s = text(&r.citations[0]);
    assert!(
        s.starts_with("see ") && s.ends_with(" here") && s.contains("312"),
        "{s}"
    );
    assert!(!text(&r.citations[2]).contains("312"));
    let numeric = Catalog::open(dir.path())?.resolve(NUMBER)?;
    assert!(matches!(
        Review::read(&doc)?.render(&numeric, "en-US"),
        Err(Issue::HiddenPage)
    ));
    doc.citations[0].code = Citation::new(
        vec!["B".into()],
        Options {
            suppress_year: true,
            ..options.clone()
        },
    )
    .map_err(|_| "code")?
    .code();
    assert!(matches!(
        Review::read(&doc)?.render(&style, ""),
        Err(Issue::Suppressed)
    ));
    doc.citations[0].tags.push("A".into());
    doc.citations[0].code = Citation::new(doc.citations[0].tags.clone(), options)
        .map_err(|_| "code")?
        .code();
    assert!(matches!(
        Review::read(&doc)?.render(&style, ""),
        Err(Issue::GroupPage)
    ));
    Ok(())
}

#[test]
fn portable_public_snapshot_is_versioned_and_never_overrides_a_source_change() -> Test {
    let dir = tempfile::tempdir()?;
    let style = Catalog::open(dir.path())?.resolve(NUMBER)?;
    let mut doc = data()?;
    let layout = Review::read(&doc)?.render(&style, "en-US")?;
    assert!(
        layout.snapshot.contains("Atlas")
            && !["private", "internal", "Unused"]
                .iter()
                .any(|s| layout.snapshot.contains(s))
    );
    doc.state = Some(layout.snapshot.clone());
    let replay = Review::read(&doc)?;
    assert_eq!(replay.previous.as_ref(), Some(&layout.revision));
    assert_eq!(layout.revision.id, NUMBER);
    assert_eq!(layout.revision.locale, "en-US");
    assert_eq!(
        replay.previous.as_ref().map(|r| &r.revision),
        Some(&style.revision)
    );
    assert_eq!(replay.render(&style, "en-US")?.rendered, layout.rendered);
    let mut snapshot: serde_json::Value = serde_json::from_str(&layout.snapshot)?;
    snapshot["version"] = 2.into();
    doc.state = Some(snapshot.to_string());
    assert!(matches!(Review::read(&doc), Err(Issue::Version)));
    doc.state = Some(layout.snapshot.replace("Atlas", "Alien"));
    assert!(matches!(Review::read(&doc), Err(Issue::Mismatch)));
    doc.state = Some(layout.snapshot);
    doc.citations.remove(1);
    let smaller = Review::read(&doc)?;
    assert_eq!(smaller.references.len(), 1);
    assert!(!smaller.render(&style, "en-US")?.snapshot.contains("Atlas"));
    doc.sources.clear();
    assert!(matches!(Review::read(&doc), Err(Issue::Source)));
    Ok(())
}

#[test]
fn csl_details_match_direct_rendering_in_drafts_and_reopened_copies() -> Test {
    use reference_citation::{Cite, engine};
    use reference_word_docx::{Document, draft::Draft};
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path().join("styles"))?;
    let mut reference = Review::read(&data()?)?.references.remove(0);
    reference.bibliography.abstract_text = Some("private".into());
    for (name, value) in [
        ("journal-abbreviation", "J Fict Sci"),
        ("print-date", "2025 Jun 14"),
        ("article-number", "e12345"),
        ("volume", "7"),
        ("issue", "5"),
        ("notes", "private"),
    ] {
        reference
            .bibliography
            .metadata
            .push(reference_domain::MetadataField {
                name: name.into(),
                value: value.into(),
                author: None,
            });
    }
    let work = Work::new(&"a".repeat(32), &reference)?;
    let works = std::collections::HashMap::from([("A".into(), work)]);
    for (odt, name) in [(true, "draft.odt"), (false, "draft.docx")] {
        let path = dir.path().join(name);
        manuscript(&path, odt)?;
        let doc = Draft::open(&path)?.bind(&works)?;
        let review = Review::read(doc.inventory())?;
        for (index, id) in [NUMBER, AUTHOR].into_iter().enumerate() {
            let style = catalog.resolve(id)?;
            let direct = engine::render(
                &style.xml,
                "en-US",
                std::slice::from_ref(&reference),
                &[vec![Cite {
                    id: reference.id,
                    page: None,
                }]],
            )?;
            let expected = direct.bibliography[0]
                .iter()
                .map(|r| r.text.as_str())
                .collect::<String>();
            assert!(expected.contains("e12345"), "{expected}");
            let layout = review.render(&style, "en-US")?;
            assert_eq!(
                text(&layout.rendered.bibliography[0]),
                expected,
                "{name} {id}"
            );
            assert!(!layout.snapshot.contains("private"));
            if odt {
                let output = dir.path().join(format!("formatted{index}.odt"));
                doc.submission_rendered_copy(&output, &layout.rendered)?;
                assert!(
                    Draft::preview(&output)?
                        .1
                        .iter()
                        .any(|p| p.text.contains("e12345"))
                );
            } else {
                let csl = dir.path().join(format!("csl{index}.docx"));
                let native = dir.path().join(format!("native{index}.docx"));
                doc.csl_copy(&csl, &layout.rendered, &layout.snapshot)?;
                doc.word_rendered_copy(&native, &layout.rendered)?;
                for output in [csl, native] {
                    let opened = Document::open(&output)?;
                    let saved = Review::read(opened.inventory())?;
                    assert_eq!(saved.render(&style, "en-US")?.rendered, layout.rendered);
                }
            }
        }
    }
    Ok(())
}

#[test]
fn manuscript_doi_overrides_stale_resolver_even_without_a_native_link() -> Test {
    use reference_domain::MetadataField;
    use reference_word_docx::draft::Draft;
    let dir = tempfile::tempdir()?;
    let style = Catalog::open(dir.path().join("styles"))?.resolve(AUTHOR)?;
    let mut reference = Review::read(&data()?)?.references.remove(0);
    reference.bibliography.metadata.push(MetadataField {
        name: "url".into(),
        value: "https://doi.org/10.1000/old".into(),
        author: None,
    });
    for (odt, name) in [(true, "draft.odt"), (false, "draft.docx")] {
        let path = dir.path().join(name);
        manuscript(&path, odt)?;
        for doi in [
            "10.1000/new%2Fdoi",
            "10.1000/(SICI)1234<3::AID-X>3.0.CO;2-Z",
        ] {
            reference.bibliography.doi = Some(doi.into());
            let (work, conflict) = Work::for_review(&"a".repeat(32), &reference)?;
            assert!(conflict, "{doi}");
            let works = std::collections::HashMap::from([("A".into(), work)]);
            let doc = Draft::open(&path)?.bind(&works)?;
            let review = Review::read(doc.inventory())?;
            assert_eq!(review.references[0].bibliography.doi.as_deref(), Some(doi));
            let layout = review.render(&style, "en-US")?;
            let bibliography = text(&layout.rendered.bibliography[0]);
            assert!(
                bibliography.contains(doi) && !bibliography.contains("old"),
                "{bibliography}"
            );
        }
    }
    Ok(())
}
