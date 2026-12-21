use reference_citation::{
    BUILTINS, Cite, Rendered, RichText, catalog::Catalog, editor, engine::render,
};
use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind,
};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

const NAMES: [&str; 10] = [
    "Rowan", "Sable", "Flint", "Orchid", "Lyric", "Opal", "Frost", "Meadow", "Aster", "Thistle",
];
const JOURNAL: &str = "Journal of Fictional Archives";
const SHORT: &str = "J Fict Arch";

fn article(id: i64, title: &str) -> TestResult<Reference> {
    Ok(Reference {
        id: ReferenceId(id),
        citation_key: CitationKey::new(format!("sample{id}")).ok_or("invalid test key")?,
        bibliography: Bibliography {
            kind: ReferenceKind::JournalArticle,
            title: title.into(),
            authors: NAMES
                .into_iter()
                .map(|family| Author::Person {
                    family: family.into(),
                    given: "Mira".into(),
                })
                .collect(),
            year: Some(2024),
            container_title: Some(JOURNAL.into()),
            doi: Some("10.0000/synthetic.42".into()),
            pmid: Some("00000000".into()),
            abstract_text: None,
            metadata: [
                ("volume", "8"),
                ("pages", "142-149"),
                ("journal-abbreviation", SHORT),
                ("publication-date", "2024-04-15"),
            ]
            .into_iter()
            .map(|(name, value)| MetadataField {
                name: name.into(),
                value: value.into(),
                author: None,
            })
            .collect(),
        },
    })
}

fn cite(id: i64) -> Cite {
    Cite {
        id: ReferenceId(id),
        page: None,
    }
}

fn cluster(ids: &[i64]) -> Vec<Cite> {
    ids.iter().copied().map(cite).collect()
}

fn plain(text: &RichText) -> String {
    text.iter().map(|run| run.text.as_str()).collect()
}

fn sample(index: usize) -> TestResult<Rendered> {
    let work = article(1, "Indexing field notes in a simulated lunar archive.")?;
    Ok(render(BUILTINS[index], "", &[work], &[cluster(&[1])])?)
}

#[test]
fn six_styles_apply_their_labels_names_and_journal_forms() -> TestResult {
    let cases = [
        ("(1)", "1.", 6, SHORT),
        ("(Rowan et al., 2024)", "", 10, JOURNAL),
        ("1", "1.", 3, SHORT),
        ("1", "1.", 1, SHORT),
        ("(1)", "(1)", 10, JOURNAL),
        ("[1]", "[1]", 10, SHORT),
    ];
    for (index, (citation, number, names, journal)) in cases.into_iter().enumerate() {
        let result = sample(index)?;
        assert_eq!(result.citations.len(), 1);
        assert_eq!(plain(&result.citations[0]), citation, "style {index}");
        assert_eq!(result.bibliography.len(), 1);
        let entry = plain(&result.bibliography[0]);
        if !number.is_empty() {
            assert!(entry.starts_with(&format!("{number} ")), "{index}: {entry}");
        }
        assert!(entry.contains(journal), "{index}: {entry}");
        for (i, name) in NAMES.iter().enumerate() {
            assert_eq!(entry.contains(name), i < names, "{index}: {entry}");
        }
        assert_eq!(
            entry.contains("et al."),
            names < NAMES.len(),
            "{index}: {entry}"
        );
    }
    Ok(())
}

#[test]
fn preserve_inline_formats_identifiers_and_hanging_indent() -> TestResult {
    let nlm = sample(0)?;
    let entry = plain(&nlm.bibliography[0]);
    assert!(
        entry.contains("142-9") || entry.contains("142\u{2013}9"),
        "{entry}"
    );
    assert!(
        entry.contains("10.0000/synthetic.42") && entry.contains("00000000"),
        "{entry}"
    );
    let apa = sample(1)?;
    assert!(apa.hanging_indent);
    let body = &apa.bibliography[0];
    assert!(body.iter().any(|r| r.italic && r.text.contains(JOURNAL)));
    assert!(
        body.iter()
            .any(|r| r.url.as_deref() == Some("https://doi.org/10.0000/synthetic.42"))
    );
    for index in [2, 3] {
        let result = sample(index)?;
        assert!(
            result.citations[0]
                .iter()
                .any(|r| r.superscript && r.text == "1")
        );
        let body = &result.bibliography[0];
        assert!(body.iter().any(|r| r.italic && r.text.contains(SHORT)));
        if index == 3 {
            assert!(body.iter().any(|r| r.bold && r.text.contains('8')));
        }
    }
    Ok(())
}

#[test]
fn repeated_citations_share_a_number_and_reordering_renumbers_the_group() -> TestResult {
    let works = [
        article(3, "Zinc")?,
        article(1, "Amber")?,
        article(2, "Bronze")?,
    ];
    let groups = [cluster(&[1, 2]), cluster(&[3]), cluster(&[1])];
    let result = render(BUILTINS[0], "", &works, &groups)?;
    assert_eq!(
        result.citations.iter().map(plain).collect::<Vec<_>>(),
        ["(1,2)", "(3)", "(1)"]
    );
    assert_eq!(result.bibliography.len(), 3);
    for (index, title) in ["Amber", "Bronze", "Zinc"].iter().enumerate() {
        let entry = plain(&result.bibliography[index]);
        assert!(
            entry.starts_with(&format!("{}. ", index + 1)) && entry.contains(title),
            "{entry}"
        );
    }
    let groups = [cluster(&[3]), cluster(&[1]), cluster(&[3, 1])];
    let reordered = render(BUILTINS[0], "", &works, &groups)?;
    assert_eq!(reordered.bibliography.len(), 2);
    assert!(plain(&reordered.bibliography[0]).contains("Zinc"));
    assert!(plain(&reordered.bibliography[1]).contains("Amber"));
    let grouped = render(BUILTINS[5], "", &works, &[cluster(&[3, 1, 2])])?;
    assert_eq!(plain(&grouped.citations[0]), "[1\u{2013}3]");
    Ok(())
}

#[test]
fn author_date_suffix_follows_bibliography_order_even_when_cited_in_reverse() -> TestResult {
    let mut works = [article(1, "Zinc")?, article(2, "Amber")?];
    for work in &mut works {
        work.bibliography.authors.truncate(1);
    }
    let groups = [cluster(&[1]), cluster(&[2]), cluster(&[1])];
    let result = render(BUILTINS[1], "", &works, &groups)?;
    assert_eq!(result.bibliography.len(), 2);
    for (entry, (title, year)) in result
        .bibliography
        .iter()
        .zip([("Amber", "2024a"), ("Zinc", "2024b")])
    {
        let text = plain(entry);
        assert!(text.contains(title) && text.contains(year), "{text}");
    }
    assert_eq!(
        result.citations.iter().map(plain).collect::<Vec<_>>(),
        ["(Rowan, 2024b)", "(Rowan, 2024a)", "(Rowan, 2024b)"]
    );
    let together = render(BUILTINS[1], "", &works, &[cluster(&[1, 2])])?;
    assert_eq!(plain(&together.citations[0]), "(Rowan, 2024a, 2024b)");
    works[1].bibliography.authors = vec![Author::Organization("Sable".into())];
    let separate = render(BUILTINS[1], "", &works, &[cluster(&[1, 2])])?;
    assert_eq!(plain(&separate.citations[0]), "(Rowan, 2024; Sable, 2024)");
    Ok(())
}

#[test]
fn locator_is_distinct_from_published_pages_and_warns_when_the_style_omits_it() -> TestResult {
    let works = [article(1, "Amber")?];
    let groups = [vec![Cite {
        id: ReferenceId(1),
        page: Some("145".into()),
    }]];
    let apa = render(BUILTINS[1], "", &works, &groups)?;
    let text = plain(&apa.citations[0]);
    assert!(text.contains("145"), "{text}");
    let body = plain(&apa.bibliography[0]);
    assert!(
        body.contains("142") && body.contains("149") && !body.contains("145"),
        "{body}"
    );
    let nlm = render(BUILTINS[0], "", &works, &groups)?;
    assert_eq!(plain(&nlm.citations[0]), "(1)");
    assert!(
        nlm.warnings
            .iter()
            .any(|warning| warning.id == ReferenceId(1) && warning.message.contains("locator"))
    );
    Ok(())
}

#[test]
fn numeric_range_collapse_never_hides_a_requested_page() -> TestResult {
    let works = [article(1, "A")?, article(2, "B")?, article(3, "C")?];
    let mut group = cluster(&[1, 2, 3]);
    group[1].page = Some("145".into());
    let result = render(BUILTINS[2], "", &works, &[group])?;
    let citation = plain(&result.citations[0]);
    assert!(citation.contains("145"), "{citation}");
    Ok(())
}

#[test]
fn punctuation_conflicts_are_reported_without_changing_the_stored_title() -> TestResult {
    let works = [article(1, "Indexing lunar samples.")?];
    let result = render(BUILTINS[5], "", &works, &[cluster(&[1])])?;
    let text = plain(&result.bibliography[0]);
    assert!(text.contains("samples.,"), "{text}");
    assert!(result.warnings.iter().any(|warning| {
        warning.id == ReferenceId(1) && warning.message.contains("punctuation")
    }));
    assert_eq!(works[0].bibliography.title, "Indexing lunar samples.");
    Ok(())
}

fn ambiguous_pairs() -> TestResult<[Reference; 8]> {
    let mut works = [
        article(1, "Zinc")?,
        article(2, "Amber")?,
        article(3, "Marble")?,
        article(4, "Bronze")?,
        article(5, "Garnet")?,
        article(6, "Copper")?,
        article(7, "Lapis")?,
        article(8, "Dust")?,
    ];
    for (index, work) in works.iter_mut().enumerate() {
        work.bibliography.authors.truncate(1);
        work.bibliography.authors[0] = Author::Person {
            family: NAMES[index / 2].into(),
            given: "Mira".into(),
        };
    }
    Ok(works)
}

#[test]
fn each_ambiguous_group_uses_its_own_bibliography_order() -> TestResult {
    let works = ambiguous_pairs()?;
    let groups: Vec<_> = (1..=8).map(|id| vec![cite(id)]).collect();
    let result = render(BUILTINS[1], "", &works, &groups)?;
    for (index, text) in result.citations.iter().map(plain).enumerate() {
        let expected = if index % 2 == 0 { "2024b" } else { "2024a" };
        assert!(text.contains(expected), "{index}: {text}");
        let title = &works[index].bibliography.title;
        assert!(
            result
                .bibliography
                .iter()
                .map(plain)
                .any(|entry| entry.contains(title) && entry.contains(expected)),
            "{title}"
        );
    }
    Ok(())
}

#[test]
fn personal_apa_copies_keep_the_original_year_suffixes_after_edits() -> TestResult {
    let temp = tempfile::tempdir()?;
    let catalog = Catalog::open(temp.path())?;
    let draft = catalog.draft(
        "http://www.zotero.org/styles/apa",
        "Private call-number study",
    )?;
    let works = ambiguous_pairs()?;
    let groups: Vec<_> = (1..=8).map(|id| vec![cite(id)]).collect();
    let original = render(BUILTINS[1], "", &works, &groups)?;
    let copy = render(&draft.xml, "", &works, &groups)?;
    assert_eq!(
        copy.citations.iter().map(plain).collect::<Vec<_>>(),
        original.citations.iter().map(plain).collect::<Vec<_>>()
    );
    assert_eq!(copy.bibliography, original.bibliography);
    let mut options = editor::inspect(&draft.xml)?;
    options.citation.prefix = "[".into();
    options.citation.suffix = "]".into();
    options.citation.et_al_min = 5;
    options.citation.et_al_use_first = 2;
    options.page_range = "minimal-two".into();
    let xml = editor::apply(&draft.xml, &options)?;
    let edited = render(&xml, "", &works, &groups)?;
    for (text, expected) in edited.bibliography.iter().zip(&original.bibliography) {
        let year = if plain(expected).contains("2024a") {
            "2024a"
        } else {
            "2024b"
        };
        assert!(plain(text).contains(year));
    }
    assert_eq!(edited.citations.len(), original.citations.len());
    for (text, expected) in edited.citations.iter().zip(&original.citations) {
        assert_eq!(
            plain(text),
            plain(expected).replace('(', "[").replace(')', "]")
        );
    }
    Ok(())
}

#[test]
fn localized_terms_can_be_overridden_but_invalid_tags_are_rejected() -> TestResult {
    let works = [article(1, "Amber")?];
    let cluster = [cluster(&[1])];
    let ja = render(BUILTINS[4], "", &works, &cluster)?;
    let en = render(BUILTINS[4], "en-US", &works, &cluster)?;
    assert_ne!(plain(&ja.bibliography[0]), plain(&en.bibliography[0]));
    assert!(render(BUILTINS[4], "../en", &works, &cluster).is_err());
    let partial = render(BUILTINS[4], "zh-Hant-TW", &works, &cluster)?;
    assert!(
        partial
            .warnings
            .iter()
            .any(|w| w.message.contains("Locale"))
    );
    Ok(())
}

#[test]
fn japanese_names_and_organizations_remain_in_published_order() -> TestResult {
    let mut work = article(1, "Synthetic study")?;
    work.bibliography.authors = vec![
        Author::Person {
            family: "\u{5c71}\u{7530}".into(),
            given: "\u{592a}\u{90ce}".into(),
        },
        Author::Organization("\u{67b6}\u{7a7a}\u{7814}\u{7a76}\u{73ed}".into()),
    ];
    let result = render(BUILTINS[4], "", &[work], &[cluster(&[1])])?;
    let text = plain(&result.bibliography[0]);
    let (start, _) = text
        .split_once("\u{67b6}\u{7a7a}\u{7814}\u{7a76}\u{73ed}")
        .ok_or("missing group author")?;
    assert!(start.contains("\u{5c71}\u{7530}\u{592a}\u{90ce}"), "{text}");
    assert!(
        text.contains("\u{5dfb} 8") && text.contains("\u{30da}\u{30fc}\u{30b8}"),
        "{text}"
    );
    Ok(())
}

#[test]
fn citation_key_suffixes_do_not_determine_the_printed_years() -> TestResult {
    let mut works = [
        article(1, "\u{3046}\u{3064}\u{75c7}\u{72b6}")?,
        article(2, "PHQ-9 and HAM-D")?,
    ];
    for (work, key) in works.iter_mut().zip(["study2024a", "study2024b"]) {
        work.citation_key = CitationKey::new(key).ok_or("invalid test key")?;
        work.bibliography.authors = vec![Author::Person {
            family: "\u{5c71}\u{7530}".into(),
            given: "\u{592a}\u{90ce}".into(),
        }];
    }
    let result = render(BUILTINS[1], "", &works, &[cluster(&[1]), cluster(&[2])])?;
    assert!(plain(&result.citations[0]).contains("2024b"));
    assert!(plain(&result.citations[1]).contains("2024a"));
    assert!(plain(&result.bibliography[0]).contains("PHQ-9"));
    assert_eq!(works[0].citation_key.as_str(), "study2024a");
    Ok(())
}

#[test]
fn an_external_style_is_executed_and_a_style_without_a_bibliography_is_rejected() -> TestResult {
    let works = [article(1, "Synthetic & <title>")?];
    let groups = [cluster(&[1])];
    let xml = BUILTINS[0].replace(r#"prefix="(" suffix=")""#, r#"prefix="<" suffix=">""#);
    assert!(render(&xml, "", &works, &groups).is_err());
    let xml = r#"<style class="in-text" version="1.0" xmlns="http://purl.org/net/xbiblio/csl">
        <info><title>Example</title><id>urn:synthetic</id><updated>2026-01-01T00:00:00Z</updated></info>
        <citation><layout prefix="{" suffix="}"><text variable="citation-number"/></layout></citation>
        <bibliography><layout><text variable="title" vertical-align="sub"/></layout></bibliography>
        </style>"#;
    let result = render(xml, "", &works, &groups)?;
    assert_eq!(plain(&result.citations[0]), "{1}");
    assert_eq!(plain(&result.bibliography[0]), "Synthetic & <title>");
    assert!(result.bibliography[0].iter().any(|r| r.subscript));
    let without = xml
        .split_once("<bibliography>")
        .ok_or("missing bibliography")?
        .0;
    assert!(render(&format!("{without}</style>"), "", &works, &groups).is_err());
    Ok(())
}

#[test]
fn missing_ids_ambiguous_sources_empty_groups_and_invalid_styles_fail_closed() -> TestResult {
    let refs = [article(1, "Amber")?];
    let cite_one = [cluster(&[1])];
    for groups in [vec![], vec![vec![]], vec![cluster(&[9])]] {
        assert!(render(BUILTINS[0], "", &refs, &groups).is_err());
    }
    let duplicate = [refs[0].clone(), article(1, "Another source")?];
    assert!(render(BUILTINS[0], "", &duplicate, &cite_one).is_err());
    assert!(render("<style/>", "", &refs, &cite_one).is_err());
    assert!(render(BUILTINS[6], "", &refs, &cite_one).is_err());
    Ok(())
}

#[test]
fn removing_b_reuses_a_and_moves_c_to_two_without_mutating_the_library() -> TestResult {
    let works = [
        article(1, "Amber")?,
        article(2, "Bronze")?,
        article(3, "Zinc")?,
    ];
    let original = works.clone();
    let initial = [cluster(&[1, 2]), cluster(&[3]), cluster(&[1])];
    let before = render(BUILTINS[0], "", &works, &initial)?;
    assert_eq!(
        before.citations.iter().map(plain).collect::<Vec<_>>(),
        ["(1,2)", "(3)", "(1)"]
    );
    assert_eq!(before.bibliography.len(), 3);

    let edited = [cluster(&[1]), cluster(&[3]), cluster(&[1])];
    let after = render(BUILTINS[0], "", &works, &edited)?;
    assert_eq!(
        after.citations.iter().map(plain).collect::<Vec<_>>(),
        ["(1)", "(2)", "(1)"]
    );
    let entries = after.bibliography.iter().map(plain).collect::<Vec<_>>();
    assert_eq!(entries.len(), 2);
    assert!(entries[0].starts_with("1. ") && entries[0].contains("Amber"));
    assert!(entries[1].starts_with("2. ") && entries[1].contains("Zinc"));
    assert!(!entries.join(" ").contains("Bronze"));
    assert_eq!(works, original);
    Ok(())
}
