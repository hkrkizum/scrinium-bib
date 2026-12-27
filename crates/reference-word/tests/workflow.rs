use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind,
};
use reference_word::protocol::{Choice, Mode, Request, Work};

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
fn roundtrip_only_public_metadata_and_reject_stale_or_malformed_answers() -> Result<(), &'static str>
{
    let req = Request::new(9, Mode::Insert, "abc.docx", 83)?;
    let copy = Request::decode(&req.encode()?)?;
    assert_eq!(copy.document(), "abc.docx");
    assert_eq!(copy.position(), 83);
    let answer = Choice::Selected(work()?);
    let bytes = copy.answer(&answer)?;
    let payload = std::str::from_utf8(&bytes).map_err(|_| "utf8")?;
    assert!(!payload.contains("private"));
    assert!(payload.contains("Review"));
    assert_eq!(req.accept(&bytes)?, answer);
    assert!(
        Request::new(10, Mode::Insert, "abc.docx", 83)?
            .accept(&bytes)
            .is_err()
    );
    assert!(
        Request::new(9, Mode::Correct, "abc.docx", 83)?
            .accept(&bytes)
            .is_err()
    );
    assert!(req.accept(&bytes[..bytes.len() - 1]).is_err());
    assert!(req.accept(&vec![0; 131073]).is_err());
    assert!(Request::decode(br#"{"version":9,"id":1}"#).is_err());
    assert!(Request::new(0, Mode::Insert, "x", 5).is_err());
    assert!(Request::new(1, Mode::Insert, "x\ny", 5).is_err());
    assert!(
        req.accept(payload.replace("JournalArticle", "<hack>").as_bytes())
            .is_err()
    );
    assert_eq!(
        req.accept(&req.answer(&Choice::Cancelled)?)?,
        Choice::Cancelled
    );
    Ok(())
}

#[test]
fn invalid_library_and_impossible_names_do_not_cross_the_process_boundary()
-> Result<(), &'static str> {
    let mut reference = sample()?;
    assert!(Work::new("C:/id", &reference).is_err());
    reference.bibliography.title = "a\u{1}b".into();
    assert!(Work::new(&"b".repeat(32), &reference).is_err());
    Ok(())
}

use reference_word::Blocked;
use reference_word::xml::{duplicate_candidate, parse_source, resolve_history};

#[test]
fn duplicate_candidate_allows_only_unmodified_initial_sources() -> Result<(), &'static str> {
    let work = work()?;
    let xml = work.source_xml("SCR17", None).map_err(|_| "encode")?;
    assert_eq!(duplicate_candidate(&xml), Ok(Some(work.clone())));
    let reordered = xml
        .replace(
            "http://schemas.openxmlformats.org/officeDocument/2006/bibliography",
            "http://schemas.microsoft.com/office/word/2004/10/bibliography",
        )
        .replace("<b:Tag>SCR17</b:Tag>", "")
        .replace(
            "</b:Source>",
            "<b:RefOrder>2</b:RefOrder>\n <b:Tag>SCR17</b:Tag></b:Source>",
        );
    assert_eq!(duplicate_candidate(&reordered), Ok(Some(work.clone())));
    for changed in [
        work.source_xml("SCR17_2", Some("SCR17"))
            .map_err(|_| "revision")?,
        xml.replace("Scrinium:1:", "Manual:1:"),
        xml.replace("Review", "Updated"),
        xml.replace(":17:", ":017:"),
        xml.replace("<b:Source ", "<b:Source local='note' "),
        xml.replace("<b:Person>", "<b:Person role='editor'>"),
        xml.replace("<b:Person>", "<b:Person><!--note-->"),
        xml.replace("<b:Person>", "<b:Person><b:Middle/>"),
        xml.replace("<b:Person>", "<b:Person>Other"),
        xml.replace("<b:Tag>", "<?extra note?><b:Tag>"),
        format!("<!--note-->{xml}"),
    ] {
        assert!(
            !matches!(duplicate_candidate(&changed), Ok(Some(_))),
            "{changed}"
        );
    }
    Ok(())
}

#[test]
fn duplicate_candidate_refuses_word_identity_and_extra_fields() -> Result<(), &'static str> {
    let xml = work()?.source_xml("SCR17", None).map_err(|_| "encode")?;
    for extra in [
        "<b:Guid>{6D86D06C-9022-4932-8D4C-84C2B0843381}</b:Guid>",
        "<b:LCID>1041</b:LCID>",
        "<b:RefOrder>1</b:RefOrder><b:RefOrder>2</b:RefOrder>",
        "<b:RefOrder>1a</b:RefOrder>",
        "<b:RefOrder>1<!--extra--></b:RefOrder>",
        "<b:RefOrder custom='note'>1</b:RefOrder>",
        "<b:RefOrder><b:Note>1</b:Note></b:RefOrder>",
        "<b:Unexpected/>",
        "<b:Volume/>",
    ] {
        let changed = xml.replace("</b:Source>", &format!("{extra}</b:Source>"));
        assert!(
            !matches!(duplicate_candidate(&changed), Ok(Some(_))),
            "{extra}"
        );
    }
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
    assert_eq!(work()?.differences(&legacy), Ok(String::new()));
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
fn manual_contributors_cannot_disappear_during_correction() -> Result<(), &'static str> {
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
        assert!(work()?.differences(&changed).is_err());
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
fn correction_distinguishes_author_components_and_roles() -> Result<(), &'static str> {
    let xml = work()?.source_xml("SCR17", None).map_err(|_| "source")?;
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
        let diff = new.differences(&xml).map_err(|_| "diff")?;
        assert!(diff.contains("Author"), "{diff}");
    }
    Ok(())
}

use reference_word::{
    field::Citation,
    protocol::{Cluster, Options},
};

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
    let changed = field.replace("SCR9", "SCR11")?;
    assert!(changed.contains(r"\l 1041") && changed.contains("MERGEFORMAT"));
    assert_eq!(Citation::parse(&changed)?.tags, ["SCR1", "SCR11"]);
    assert!(field.replace("SCR9", "SCR1").is_err());
    let edit = field.edit(vec!["SCR9".into()], Options::default())?;
    assert_eq!(Citation::parse(&edit)?.options, Options::default());
    assert!(edit.contains(r"\l 1041"));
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
fn editing_binds_the_original_cluster_and_cannot_open_files_by_command() -> Result<(), &'static str>
{
    let mut reference = sample()?;
    reference.id = ReferenceId(20);
    let first = work()?;
    let xml = first.source_xml("SCR17", None).map_err(|_| "xml")?;
    assert_eq!(reference_word::xml::work(&xml), Ok(first.clone()));
    assert!(reference_word::xml::work(&xml.replace("Review", "Changed")).is_err());
    let mut cluster = Cluster {
        works: vec![first.clone(), Work::new(&"a".repeat(32), &reference)?],
        options: Options::default(),
    };
    let request = Request::existing(42, Mode::Edit, "Example.docx", 13, cluster.clone())?;
    assert_eq!(
        Request::decode(&request.encode()?)?.cluster(),
        Some(&cluster)
    );
    cluster.works.reverse();
    let answer = Choice::Cite(cluster.clone());
    assert_eq!(request.accept(&request.answer(&answer)?)?, answer);
    assert!(request.answer(&Choice::Opened).is_err());
    assert!(request.answer(&Choice::Selected(first.clone())).is_err());
    let pdf = Request::existing(5, Mode::Pdf, "Example.docx", 4, cluster.clone())?;
    assert!(pdf.answer(&answer).is_err());
    assert_eq!(pdf.accept(&pdf.answer(&Choice::Opened)?)?, Choice::Opened);
    cluster.options.page = "3\\m SCR2".into();
    assert!(cluster.validate().is_err());
    cluster.options.page.clear();
    cluster.works.push(first);
    assert!(cluster.validate().is_err());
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
