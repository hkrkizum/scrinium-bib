use reference_citation::{
    Cite,
    catalog::Catalog,
    engine::render,
    layout::{self, Layouts, Slot},
    output::Document,
};
use reference_domain::{
    Author, Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind as K,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn example() -> TestResult<String> {
    let dir = tempfile::tempdir()?;
    let mut catalog = Catalog::open(dir.path())?;
    let id = "http://www.zotero.org/styles/nlm-citation-sequence";
    let clone = catalog.duplicate(id, "Personal example")?;
    Ok(catalog.resolve(&clone.id)?.xml)
}

fn slot(field: &str, prefix: &str, suffix: &str) -> Slot {
    Slot {
        field: field.into(),
        prefix: prefix.into(),
        suffix: suffix.into(),
    }
}

fn layouts() -> Layouts {
    Layouts::from([(
        "article-journal".into(),
        vec![
            slot("title", "", ""),
            slot("volume", " (", ")"),
            slot("issued", " [", "]"),
        ],
    )])
}

#[test]
fn custom_fields_are_guarded_and_removable_without_rewriting_macros() -> TestResult {
    let xml = example()?;
    let mut edit = layouts();
    let output = layout::apply(&xml, &edit)?;
    assert_ne!(output, xml);
    let (plain, options) = layout::split(&output)?;
    assert_eq!(plain, xml);
    assert_eq!(options, edit);
    assert_eq!(layout::apply(&output, &options)?, output);
    edit.clear();
    assert_eq!(layout::apply(&output, &edit)?, xml);
    let tampered = output.replacen(
        r#"variable="volume" prefix=" (""#,
        r#"variable="volume" prefix=" (((""#,
        1,
    );
    assert_ne!(output, tampered);
    assert!(layout::split(&tampered).is_err());
    Ok(())
}

#[test]
fn choose_by_kind_and_use_only_the_punctuation_for_present_fields() -> TestResult {
    let xml = layout::apply(&example()?, &layouts())?;
    let work = |kind, id, title: &str| -> TestResult<Reference> {
        Ok(Reference {
            id: ReferenceId(id),
            citation_key: CitationKey::new(format!("ref{id}")).ok_or("invalid")?,
            bibliography: Bibliography {
                kind,
                title: title.into(),
                authors: vec![Author::Organization("Imaginary group".into())],
                year: Some(2024),
                container_title: None,
                abstract_text: None,
                doi: None,
                pmid: None,
                metadata: vec![],
            },
        })
    };
    let works = [
        work(K::JournalArticle, 1, "Study")?,
        work(K::Book, 2, "Atlas")?,
    ];
    let cited = works
        .iter()
        .map(|r| Cite {
            id: r.id,
            page: None,
        })
        .collect();
    let out = render(&xml, "", &works, &[cited])?;
    let rendered = Document::new(&out.bibliography, false)?;
    let first = rendered.plain.lines().next().ok_or("no article")?;
    assert!(first.starts_with("1. Study [2024]"), "{first}");
    assert!(!first.contains("()") && !first.contains("group"));
    assert!(
        rendered
            .plain
            .lines()
            .nth(1)
            .is_some_and(|s| s.contains("Atlas") && s.contains("group"))
    );
    Ok(())
}

#[test]
fn unknown_codes_repetitions_unbounded_and_injected_options_fail_safely() -> TestResult {
    let xml = example()?;
    for bad in [
        vec![],
        vec![slot("title", "", ""), slot("title", "", "")],
        vec![slot("author", "\n", "")],
        vec![slot("author", "", &"x".repeat(65))],
        vec![slot("title\"/>", "", "")],
    ] {
        assert!(layout::apply(&xml, &Layouts::from([("book".into(), bad)])).is_err());
    }
    assert!(
        layout::apply(
            &xml,
            &Layouts::from([("fiction".into(), vec![slot("title", "", "")])])
        )
        .is_err()
    );
    let pairs = Layouts::from([("book".into(), vec![slot("title", "<b> & \"--", "</b>")])]);
    let output = layout::apply(&xml, &pairs)?;
    assert_eq!(layout::split(&output)?.1, pairs);
    assert!(!output.contains("<b>"));
    assert!(layout::apply(reference_citation::BUILTINS[0], &layouts()).is_err());
    Ok(())
}
