use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind,
};
use reference_word::{
    Blocked,
    field::Citation,
    protocol::Work,
    xml::{self, parse_source, resolve_history},
};

fn sample() -> Result<Reference, &'static str> {
    Ok(Reference {
        id: ReferenceId(17),
        citation_key: CitationKey::new("private-key").ok_or("key")?,
        bibliography: Bibliography {
            kind: ReferenceKind::JournalArticle,
            title: "A < B & C".into(),
            authors: vec![Author::Person {
                family: "River".into(),
                given: "Ana".into(),
            }],
            year: Some(2025),
            container_title: Some("Review".into()),
            doi: Some("10.1111/test".into()),
            pmid: None,
            abstract_text: Some("private-abstract".into()),
            metadata: [
                "volume",
                "notes",
                "research-notes",
                "url",
                "custom",
                "affiliation",
            ]
            .into_iter()
            .map(|name| MetadataField {
                name: name.into(),
                value: if name == "volume" {
                    "11".into()
                } else {
                    "private-field".into()
                },
                author: None,
            })
            .collect(),
        },
    })
}

fn work() -> Result<Work, &'static str> {
    Work::new(&"a".repeat(32), &sample()?)
}

#[test]
fn legacy_saved_source_recovers_without_a_live_session() -> Result<(), &'static str> {
    // A standalone source from the earlier format. Its recorded fingerprint
    // must remain valid independently of the current XML writer.
    let saved = r#"<b:Source xmlns:b="http://schemas.microsoft.com/office/word/2004/10/bibliography">
        <b:Tag>SCR17</b:Tag><b:RefOrder>1</b:RefOrder>
        <b:SourceType>JournalArticle</b:SourceType><b:Year>2025</b:Year>
        <b:Author><b:Author><b:NameList><b:Person>
            <b:Last>River</b:Last><b:First>Ana</b:First>
        </b:Person></b:NameList></b:Author></b:Author>
        <b:Title>A &lt; B &amp; C</b:Title>
        <b:JournalName>Review</b:JournalName><b:Volume>11</b:Volume>
        <b:URL>https://doi.org/10.1111/test</b:URL>
        <b:Comments>Scrinium:1:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa:17:a02d365a9cfb9e6f3ba2ca74ac8d03b5883b38b9a7b4f49a45691fb750f1db19:SCR17:</b:Comments>
    </b:Source>"#;
    assert_eq!(xml::work(saved), Ok(work()?));
    assert_eq!(
        xml::work(&saved.replace("Review", "Changed")),
        Err(Blocked::SourceChanged)
    );
    Ok(())
}

#[test]
fn invalid_library_and_illegal_characters_cannot_enter_a_source() -> Result<(), &'static str> {
    let mut reference = sample()?;
    assert!(Work::new("C:/id", &reference).is_err());
    reference.bibliography.title = "a\u{1}b".into();
    assert!(Work::new(&"b".repeat(32), &reference).is_err());
    Ok(())
}

#[test]
fn native_xml_round_trips_with_word_reordering_and_detects_manual_edits() -> Result<(), &'static str>
{
    let work = work()?;
    let xml = work.source_xml("SCR17", None).map_err(|_| "encode")?;
    assert!(xml.contains("A &lt; B &amp; C"));
    assert!(xml.contains("<b:Person><b:Last>River</b:Last>"));
    assert!(!xml.contains("private"));
    let xml = xml.replace("<b:Title>", "<b:LCID>1033</b:LCID><b:Title>");
    let parsed = parse_source(&xml).map_err(|_| "decode")?;
    assert_eq!(parsed.tag, "SCR17");
    assert_eq!(parsed.managed, Some(work.record()));
    assert_eq!(parsed.fingerprint, work.record().fingerprint);
    let edited = parse_source(&xml.replace("Review", "Updated")).map_err(|_| "edit")?;
    assert_ne!(edited.fingerprint, parsed.fingerprint);
    assert!(parse_source(&xml.replace("<b:Title>", "<b:Title>x</b:Title><b:Title>")).is_err());
    assert!(parse_source(&xml.replace(">SCR17<", ">SCR18<")).is_err());
    assert!(work.source_xml("X\"/>", None).is_err());
    assert!(parse_source("<Source><Tag>bogus</Tag></Source>").is_err());
    Ok(())
}

#[test]
fn corrected_source_only_supersedes_uncited_matching_previous_version() -> Result<(), &'static str>
{
    let old = work()?;
    let mut new = sample()?;
    new.bibliography.title = "Corrected".into();
    let new = Work::new(&"a".repeat(32), &new)?;
    let all = vec![
        old.source_xml("SCR17", None).map_err(|_| "old")?,
        new.source_xml("SCR17_2", Some("SCR17"))
            .map_err(|_| "new")?,
    ];
    let mut list = all
        .iter()
        .map(|s| parse_source(s))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| "read")?;
    assert_eq!(
        resolve_history(&mut list, &all, &[(5, "SCR17".into())]),
        Err(Blocked::SourceChanged)
    );
    resolve_history(&mut list, &all, &[(5, "SCR17_2".into())]).map_err(|_| "supersede")?;
    assert!(list[0].managed.is_none());
    assert_eq!(list[1].managed, Some(new.record()));
    Ok(())
}

#[test]
fn legacy_word_namespace_keeps_bindings_but_mixed_xml_is_rejected() -> Result<(), &'static str> {
    const MODERN: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";
    const LEGACY: &str = "http://schemas.microsoft.com/office/word/2004/10/bibliography";
    let modern = work()?.source_xml("SCR17", None).map_err(|_| "encode")?;
    assert!(modern.contains(MODERN));
    let legacy = modern.replace(MODERN, LEGACY);
    assert_eq!(parse_source(&legacy), parse_source(&modern));
    assert_eq!(xml::work(&legacy), Ok(work()?));
    let manual = format!(r#"<Source xmlns="{LEGACY}"><Tag>Tag1</Tag></Source>"#);
    assert!(parse_source(&manual).is_ok_and(|source| source.managed.is_none()));
    for (xml, other) in [(&modern, LEGACY), (&legacy, MODERN)] {
        let mixed = xml.replace("<b:Person>", &format!(r#"<b:Person xmlns:b="{other}">"#));
        assert!(parse_source(&mixed).is_err());
        assert!(parse_source(&xml.replace("<b:Last>", "<b:Last xmlns:b=\"urn:test\">")).is_err());
    }
    assert!(parse_source(&modern.replace(MODERN, "urn:unrelated")).is_err());
    Ok(())
}

#[test]
fn manual_contributors_cannot_disappear_during_recovery() -> Result<(), &'static str> {
    let xml = work()?.source_xml("SCR17", None).map_err(|_| "encode")?;
    for role in ["Editor", "Translator", "BookAuthor"] {
        let additional = format!(
            "<b:{role}><b:NameList><b:Person><b:Last>Atlas</b:Last></b:Person></b:NameList></b:{role}>"
        );
        let changed = xml.replace(
            "</b:Author></b:Author>",
            &format!("</b:Author>{additional}</b:Author>"),
        );
        assert!(parse_source(&changed).is_err(), "Unexpected {role}");
        assert!(xml::work(&changed).is_err());
    }
    let empty = xml.replace(
        "</b:Author></b:Author>",
        "</b:Author><b:Editor/></b:Author>",
    );
    assert_eq!(parse_source(&empty), parse_source(&xml));
    Ok(())
}

fn export(reference: &Reference) -> Result<String, &'static str> {
    Work::new(&"a".repeat(32), reference)?
        .source_xml("SCR17", None)
        .map_err(|_| "encode")
}

fn linked(url: &str) -> Result<Reference, &'static str> {
    let mut reference = sample()?;
    reference.bibliography.metadata.push(MetadataField {
        name: "url".into(),
        value: url.into(),
        author: None,
    });
    Ok(reference)
}

#[test]
fn publisher_url_and_doi_survive_xml_and_a_doi_change_invalidates_the_work()
-> Result<(), &'static str> {
    let url = "https://example.org/article?volume=1&issue=2";
    let mut reference = linked(url)?;
    reference.bibliography.doi = Some("DOI: 10.1111/Test:A&B".into());
    let original = Work::new(&"a".repeat(32), &reference)?;
    let source = export(&reference)?;
    assert_eq!(source.matches("<b:URL>").count(), 1);
    assert!(!source.contains("private"));
    let read = xml::work(&source).map_err(|_| "unreadable")?;
    assert_eq!(read, original);
    let b = read.reference(ReferenceId(1))?.bibliography;
    assert_eq!(b.doi.as_deref(), Some("10.1111/Test:A&B"));
    assert!(b.metadata.iter().any(|f| f.name == "url" && f.value == url));
    reference.bibliography.doi = Some("10.1111/correction".into());
    let corrected = Work::new(&"a".repeat(32), &reference)?;
    assert_ne!(original, corrected);
    assert_ne!(
        original.record().fingerprint,
        corrected.record().fingerprint
    );
    assert_eq!(
        xml::work(&source.replace("Test:A", "Test:B")),
        Err(Blocked::SourceChanged)
    );
    assert!(xml::work(&source.replace("10.1111/Test", "file:///secret")).is_err());
    Ok(())
}

#[test]
fn resolver_comparison_ignores_query_and_fragment_without_exporting_them()
-> Result<(), &'static str> {
    for (url, expected) in [
        ("https://doi.org.:443/10.1000/old?query", true),
        ("https://doi.org/10.1000/old?source=a@b", true),
        ("http://dx.doi.org/10.1000/old#fragment", true),
        ("https://DOI.org/10.1000/NEW?query", false),
        ("https://doi.org/10.1000/new#fragment", false),
        ("https://doi.org.example.org/10.1000/old", false),
    ] {
        let mut item = linked(url)?;
        item.bibliography.doi = Some("doi:10.1000/new".into());
        let (work, conflict) = Work::for_review(&"a".repeat(32), &item)?;
        assert_eq!(conflict, expected, "{url}");
        assert_eq!(
            reference_word::protocol::doi_conflict(&item.bibliography),
            expected
        );
        let saved = work.reference(ReferenceId(1))?.bibliography;
        assert_eq!(saved.doi.as_deref(), Some("10.1000/new"));
        if !url.contains("example.org") {
            assert!(!saved.metadata.iter().any(|field| field.name == "url"));
        }
    }
    Ok(())
}

#[test]
fn explicit_doi_overrides_conflicting_resolvers_and_unsafe_links() -> Result<(), &'static str> {
    for url in [
        "https://doi.org/10.2222/old",
        "http://DX.DOI.ORG/10.2222/old",
        "https://doi.org/10.2222/old?private=1",
        "https://user:private@example.org",
        "https:///private",
        "https://host with spaces/private",
        "https://example.org\\private",
    ] {
        let source = export(&linked(url)?)?;
        assert!(
            !source.contains("private") && !source.contains("old"),
            "{url}"
        );
        let original = xml::work(&source).map_err(|_| "resolve")?;
        assert_eq!(
            original
                .reference(ReferenceId(1))?
                .bibliography
                .doi
                .as_deref(),
            Some("10.1111/test")
        );
    }
    Ok(())
}

#[test]
fn invalid_identifiers_never_hitch_a_ride_on_a_valid_public_url() -> Result<(), &'static str> {
    let mut reference = linked("https://example.org/paper")?;
    for bad in [
        "10.1111/../private",
        "file:///private",
        "10.1111/a?token=private",
    ] {
        reference.bibliography.doi = Some(bad.into());
        let source = export(&reference)?;
        assert!(source.contains("<b:URL>https://example.org/paper</b:URL>"));
        assert!(!source.contains("private"));
        let read = xml::work(&source).map_err(|_| "read")?;
        assert!(read.reference(ReferenceId(1))?.bibliography.doi.is_none());
    }
    Ok(())
}

#[test]
fn conflict_reporting_distinguishes_equivalent_links_from_different_dois()
-> Result<(), &'static str> {
    for (url, conflict) in [
        ("https://doi.org/10.1111/TEST", false),
        ("http://DX.doi.org/10.1111/test", false),
        ("https://example.org/path", false),
        ("https://doi.org/10.1111/other", true),
    ] {
        let r = linked(url)?;
        let (work, differs) = Work::for_review(&"a".repeat(32), &r)?;
        assert_eq!(differs, conflict, "{url}");
        assert_eq!(
            work.reference(ReferenceId(1))?.bibliography.doi,
            r.bibliography.doi
        );
    }
    Ok(())
}

#[test]
fn invalid_resolver_links_never_supply_doi_or_url_without_an_explicit_identifier()
-> Result<(), &'static str> {
    for url in [
        "https://doi.org/10.1234/paper?token=private",
        "https://DX.DOI.ORG/10.1234/../private",
        "https://doi.org/not-a-doi",
        "https://doi.org:443/10.1234/paper#private",
    ] {
        let mut reference = linked(url)?;
        reference.bibliography.doi = None;
        assert!(!export(&reference)?.contains("<b:URL>"));
    }
    Ok(())
}

#[test]
fn word_keeps_standard_numbers_and_uses_doi_as_a_fallback_url() -> Result<(), &'static str> {
    let mut reference = sample()?;
    let field = |name: &str, value: &str| MetadataField {
        name: name.into(),
        value: value.into(),
        author: None,
    };
    reference.bibliography.kind = ReferenceKind::Book;
    reference
        .bibliography
        .metadata
        .push(field("isbn", "9780000000002"));
    for doi in [
        "10.1111/Review:A_1",
        "DOI: 10.1111/Review:A_1",
        "https://doi.org/10.1111/Review:A_1",
        "HTTP://dx.doi.org/10.1111/Review:A_1",
    ] {
        reference.bibliography.doi = Some(doi.into());
        let xml = export(&reference)?;
        assert!(xml.contains("<b:StandardNumber>9780000000002</b:StandardNumber>"));
        assert!(xml.contains("<b:URL>https://doi.org/10.1111/Review:A_1</b:URL>"));
        assert!(parse_source(&xml).is_ok());
    }
    reference.bibliography.kind = ReferenceKind::JournalArticle;
    reference
        .bibliography
        .metadata
        .push(field("issn", "1234-5679"));
    reference
        .bibliography
        .metadata
        .push(field("url", "https://example.org/article"));
    let xml = export(&reference)?;
    assert!(xml.contains("<b:StandardNumber>1234-5679</b:StandardNumber>"));
    assert!(xml.contains("<b:URL>https://example.org/article</b:URL>"));
    assert_eq!(xml.matches("<b:URL>").count(), 1);
    assert_eq!(xml.matches("<b:StandardNumber>").count(), 1);
    Ok(())
}

#[test]
fn malformed_doi_values_never_become_public_links_or_standard_numbers() -> Result<(), &'static str>
{
    let mut reference = sample()?;
    for value in [
        "file:///private",
        "10.invalid/a",
        "10.1111/",
        "10.1111/../private",
        "10.1111/has spaces",
        "10.1111/a?token=secret",
    ] {
        reference.bibliography.doi = Some(value.to_owned());
        let xml = export(&reference)?;
        assert!(!xml.contains("<b:URL>"));
        assert!(!xml.contains("<b:StandardNumber>"));
    }
    Ok(())
}

#[test]
fn fingerprint_distinguishes_author_components_and_roles() -> Result<(), &'static str> {
    let original = work()?.record();
    for changed in [
        Author::Organization("River Ana".into()),
        Author::Person {
            family: "River Ana".into(),
            given: String::new(),
        },
    ] {
        let mut reference = sample()?;
        reference.bibliography.authors = vec![changed];
        let new = Work::new(&"a".repeat(32), &reference)?;
        assert_ne!(original.fingerprint, new.record().fingerprint);
    }
    Ok(())
}

#[test]
fn field_roundtrip_preserves_order_options_and_locale() -> Result<(), Blocked> {
    let raw = r#" CITATION "SCR1" \l 1041 \m SCR9 \p "4-8" \f "see also " \s ", fig. 2" \n \y \t \* MERGEFORMAT "#;
    let field = Citation::parse(raw)?;
    assert_eq!(field.tags, ["SCR1", "SCR9"]);
    assert_eq!(field.options.prefix, "see also ");
    assert!(
        field.options.suppress_author
            && field.options.suppress_year
            && field.options.suppress_title
    );
    assert_eq!(Citation::parse(&field.code())?, field);
    for bad in [
        r"CITATION A \m a",
        r"CITATION A \m",
        r"CITATION A \p 2 \p 3",
        r#"CITATION A \f "bad\m B""#,
        r#"CITATION A \p "unclosed"#,
        r"CITATION A \z",
        r"PAGE B",
        r#"CITATION A \p "a"junk"#,
    ] {
        assert!(Citation::parse(bad).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn public_work_rebuilds_csl_inputs_without_library_or_private_fields() -> Result<(), &'static str> {
    let saved = work()?;
    let reference = saved.reference(ReferenceId(7))?;
    assert_eq!(reference.id, ReferenceId(7));
    assert_ne!(reference.citation_key.as_str(), "private-key");
    assert_eq!(reference.bibliography.doi.as_deref(), Some("10.1111/test"));
    assert!(reference.bibliography.abstract_text.is_none());
    assert_eq!(
        reference.bibliography.authors,
        sample()?.bibliography.authors
    );
    assert_eq!(
        reference
            .bibliography
            .metadata
            .iter()
            .find(|m| m.name == "volume")
            .map(|m| m.value.as_str()),
        Some("11")
    );
    assert!(!format!("{reference:?}").contains("private"));
    assert!(saved.reference(ReferenceId(0)).is_err());
    Ok(())
}

#[test]
fn public_csl_details_are_checked_with_the_word_source() -> Result<(), &'static str> {
    let mut r = linked("https://example.org/entry")?;
    r.bibliography.kind = ReferenceKind::ElectronicArticle;
    r.bibliography.pmid = Some("12345678".into());
    r.bibliography
        .authors
        .push(Author::Organization("Collective".into()));
    for (name, value, author) in [
        ("article-number", "e12345", None),
        ("journal-abbreviation", "J Fict.", None),
        ("print-date", "2025 Jun 14", None),
        ("editor", "First & Second", None),
        ("editor", "Third: Fourth", None),
        ("editor", "private-affiliation", Some(0)),
    ] {
        r.bibliography.metadata.push(MetadataField {
            name: name.into(),
            value: value.into(),
            author,
        });
    }
    let source = export(&r)?;
    assert!(!source.contains("private"));
    let saved = xml::work(&source).map_err(|_| "read")?;
    let public = saved.reference(ReferenceId(2))?.bibliography;
    assert_eq!(public.kind, r.bibliography.kind);
    assert_eq!(public.pmid, r.bibliography.pmid);
    assert_eq!(public.authors, r.bibliography.authors);
    assert!(
        public
            .metadata
            .iter()
            .any(|f| f.name == "article-number" && f.value == "e12345")
    );
    assert_eq!(
        public
            .metadata
            .iter()
            .filter(|f| f.name == "editor")
            .map(|f| f.value.as_str())
            .collect::<Vec<_>>(),
        ["First & Second", "Third: Fourth"]
    );
    assert_eq!(
        xml::work(&source.replace("e12345", "e12346")),
        Err(Blocked::SourceChanged)
    );
    assert!(xml::work(&source.replace("editor", "notes")).is_err());
    for key in ["journal-abbreviation", "print-date"] {
        let mut edited = r.clone();
        edited
            .bibliography
            .metadata
            .iter_mut()
            .find(|f| f.name == key)
            .ok_or("missing")?
            .value
            .push('x');
        let changed = Work::new(&"a".repeat(32), &edited)?;
        assert_ne!(changed, saved);
        assert_ne!(changed.record(), saved.record());
    }
    Ok(())
}

#[test]
fn unsafe_explicit_doi_never_inherits_an_unrelated_resolver() -> Result<(), &'static str> {
    let mut reference = linked("https://doi.org/10.1111/old")?;
    for bad in [
        "10.1111/../private",
        "10.1111/a?token=private",
        "10.1111/%2E%2e/private",
    ] {
        reference.bibliography.doi = Some(bad.into());
        let (work, conflict) = Work::for_review(&"a".repeat(32), &reference)?;
        assert!(conflict);
        assert!(work.reference(ReferenceId(1))?.bibliography.doi.is_none());
        let source = export(&reference)?;
        assert!(!source.contains("old") && !source.contains("private"));
    }
    Ok(())
}

#[test]
fn new_public_sources_reject_private_publisher_links_but_keep_explicit_doi()
-> Result<(), &'static str> {
    let r = linked("https://example.org/paper?ACCESS_token=PRIVATE")?;
    let (source, warning) = Work::for_review(&"a".repeat(32), &r)?;
    assert!(warning);
    assert!(!export(&r)?.contains("PRIVATE"));
    assert_eq!(
        source.reference(ReferenceId(1))?.bibliography.doi,
        r.bibliography.doi
    );
    Ok(())
}

#[test]
fn doi_field_uses_resolver_path_without_tracking_or_secret_data() -> Result<(), &'static str> {
    let mut item = linked("https://doi.org/10.1000/a")?;
    for url in [
        "https://doi.org/10.1000/A?source=journal",
        "http://dx.doi.org/10.1000/A#page",
        "https://doi.org.:443/10.1000/A",
    ] {
        item.bibliography.doi = Some(url.into());
        let (work, conflict) = Work::for_review(&"a".repeat(32), &item)?;
        assert!(!conflict);
        assert_eq!(
            work.reference(ReferenceId(1))?.bibliography.doi.as_deref(),
            Some("10.1000/A")
        );
    }
    item.bibliography.doi = Some("https://doi.org/10.1000/A?token=SECRET".into());
    let (work, conflict) = Work::for_review(&"a".repeat(32), &item)?;
    assert!(conflict);
    assert_eq!(work.reference(ReferenceId(1))?.bibliography.doi, None);
    Ok(())
}
