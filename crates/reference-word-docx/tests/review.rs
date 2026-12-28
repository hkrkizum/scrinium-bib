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
