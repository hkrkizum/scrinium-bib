use reference_citation::{
    Cite,
    catalog::Catalog,
    editor,
    engine::render,
    layout::{self, Layouts, Slot},
    output::Document,
};
use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind as K,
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

fn journal_entry(xml: &str) -> TestResult<String> {
    let work = Reference {
        id: ReferenceId(1),
        citation_key: CitationKey::new("example").ok_or("invalid key")?,
        bibliography: Bibliography {
            kind: K::JournalArticle,
            title: "Fictional study".into(),
            authors: vec![Author::Organization("Imaginary group".into())],
            year: Some(2024),
            container_title: Some("Journal of Fictional Archives".into()),
            doi: Some("10.0000/synthetic".into()),
            abstract_text: None,
            pmid: None,
            metadata: [
                ("journal-abbreviation", "J Fict Arch"),
                ("url", "https://example.org/record"),
            ]
            .into_iter()
            .map(|(key, value)| MetadataField {
                name: key.into(),
                value: value.into(),
                author: None,
            })
            .collect(),
        },
    };
    let group = vec![Cite {
        id: work.id,
        page: None,
    }];
    let out = render(xml, "", &[work], &[group])?;
    Ok(Document::new(&out.bibliography, false)?.plain)
}

#[test]
fn type_specific_fields_follow_general_switches_and_keep_their_order_on_restore() -> TestResult {
    let base = example()?;
    let defaults = editor::inspect(&base)?;
    let fields = Layouts::from([
        (
            "article-journal".into(),
            vec![
                slot("container-title", "Journal: ", ""),
                slot("URL", " URL[", "]"),
                slot("DOI", " DOI[", "]"),
            ],
        ),
        (
            "chapter".into(),
            vec![slot("container-title", "Book: ", "")],
        ),
    ]);
    let initial = layout::apply(&base, &fields)?;
    let mut current = initial.clone();
    for (short, doi, url) in [
        (false, false, false),
        (true, true, false),
        (false, false, true),
        (true, true, true),
    ] {
        let (original, saved) = layout::split(&current)?;
        assert_eq!(saved, fields);
        let settings = editor::Options {
            doi: Some(doi),
            url: Some(url),
            journal_short: short,
            ..defaults.clone()
        };
        let edited = editor::apply(&original, &settings)?;
        current = layout::apply(&edited, &saved)?;
        let (restored, unpacked) = layout::split(&current)?;
        assert_eq!(restored, edited);
        assert_eq!(unpacked, fields);
        let text = journal_entry(&current)?;
        assert_eq!(text.contains("URL["), url, "{text}");
        assert_eq!(text.contains("example.org/record"), url, "{text}");
        assert_eq!(text.contains("DOI["), doi, "{text}");
        assert_eq!(text.contains("10.0000/synthetic"), doi, "{text}");
        assert_eq!(text.contains("J Fict Arch"), short, "{text}");
        assert_eq!(
            text.contains("Journal of Fictional Archives"),
            !short,
            "{text}"
        );
        let doc = roxmltree::Document::parse(&current)?;
        let container = doc
            .descendants()
            .find(|node| node.attribute("prefix") == Some("Book: "))
            .ok_or("chapter title slot")?;
        assert_ne!(container.attribute("form"), Some("short"));
    }
    assert_eq!(current, initial);
    let tampered = current.replace("Journal: ", "Modified: ");
    assert!(layout::split(&tampered).is_err());
    Ok(())
}

#[test]
fn reject_a_layout_that_could_only_print_disabled_links() -> TestResult {
    let base = example()?;
    let mut settings = editor::inspect(&base)?;
    settings.doi = Some(false);
    let disabled = editor::apply(&base, &settings)?;
    let fields = Layouts::from([("article-journal".into(), vec![slot("DOI", "DOI ", "")])]);
    assert!(layout::apply(&disabled, &fields).is_err());
    Ok(())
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
