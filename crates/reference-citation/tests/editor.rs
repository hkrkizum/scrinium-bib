use reference_citation::{
    BUILTINS, Cite, Rendered, RichText,
    catalog::Catalog,
    editor::{Options, apply, inspect},
    engine::render,
};
use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind,
};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

const FAMILIES: [&str; 6] = [
    "nlm-citation-sequence",
    "apa",
    "american-medical-association",
    "nature",
    "sist02",
    "elsevier-with-titles",
];

fn draft(name: &str) -> Test<String> {
    let temp = tempfile::tempdir()?;
    let catalog = Catalog::open(temp.path())?;
    let id = format!("http://www.zotero.org/styles/{name}");
    Ok(catalog.draft(&id, "Synthetic & <personal>")?.xml)
}

fn article(id: i64) -> Test<Reference> {
    Ok(Reference {
        id: ReferenceId(id),
        citation_key: CitationKey::new(format!("sample{id}")).ok_or("missing key")?,
        bibliography: Bibliography {
            kind: ReferenceKind::JournalArticle,
            title: format!("Lunar archives {id}"),
            authors: [
                "Rowan", "Orchid", "Cedar", "Sorrel", "Indigo", "Silver", "Garnet",
            ]
            .iter()
            .map(|name| Author::Person {
                family: name.to_string(),
                given: "Mira".into(),
            })
            .collect(),
            year: Some(2022 + id as i32),
            container_title: Some("Journal of Fictional Archives".into()),
            doi: Some("10.0000/fake.42".into()),
            pmid: None,
            abstract_text: None,
            metadata: [
                ("volume", "8"),
                ("pages", "142-149"),
                ("journal-abbreviation", "J Fict Arch"),
                ("url", "https://example.org/synthetic"),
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

fn output(xml: &str, works: &[Reference]) -> Test<Rendered> {
    let cites = works
        .iter()
        .map(|r| Cite {
            id: r.id,
            page: None,
        })
        .collect();
    Ok(render(xml, "", works, &[cites])?)
}

fn plain(row: &RichText) -> String {
    row.iter().map(|r| r.text.as_str()).collect()
}

#[test]
fn edits_round_trip_on_all_six_templates_and_leave_unrelated_xml_intact() -> Test {
    for (index, family) in FAMILIES.into_iter().enumerate() {
        let original = draft(family)?;
        let baseline = inspect(BUILTINS[index])?;
        assert_eq!(inspect(&original)?, baseline);
        assert!(apply(BUILTINS[index], &baseline).is_err());
        assert_eq!(apply(&original, &baseline)?, original);
        let mut options = baseline.clone();
        options.citation.prefix = "<&\"'".into();
        options.citation.suffix = ">".into();
        options.citation.delimiter = " / ".into();
        options.bibliography.prefix = "::".into();
        options.bibliography.suffix = "!!".into();
        options.bibliography.delimiter = " | ".into();
        options.bibliography.superscript = true;
        options.journal_short = !baseline.journal_short;
        options.page_range = "minimal-two".into();
        options.bibliography.et_al_min = 4;
        options.bibliography.et_al_use_first = 2;
        options.doi = options.doi.map(|_| false);
        options.url = Some(false);
        let edited = apply(&original, &options)?;
        assert_eq!(inspect(&edited)?, options, "{family}");
        assert_eq!(
            original
                .split_once("</info>")
                .map(|x| x.0.split_once("<info>").map(|p| p.1)),
            edited
                .split_once("</info>")
                .map(|x| x.0.split_once("<info>").map(|p| p.1))
        );
        assert_eq!(apply(&edited, &options)?, edited);
        assert_eq!(apply(&edited, &baseline)?, original, "{family}");
        let result = output(&edited, &[article(1)?])?;
        let body = plain(&result.bibliography[0]);
        assert!(
            body.contains("Rowan") && body.contains("Orchid") && !body.contains("Cedar"),
            "{family}: {body}"
        );
        assert!(
            body.contains(if options.journal_short {
                "J Fict Arch"
            } else {
                "Journal of Fictional Archives"
            }),
            "{family}: {body}"
        );
        assert!(
            body.contains(" | ") && body.contains("::") && body.ends_with("!!"),
            "{family}: {body}"
        );
        assert!(
            result.bibliography[0].iter().any(|r| r.superscript),
            "{family}"
        );
        assert!(
            !body.contains("fake.42") && !body.contains("example.org"),
            "{family}: {body}"
        );
    }
    Ok(())
}

#[test]
fn citation_and_reference_settings_have_separate_effects() -> Test {
    let xml = draft("vancouver-nlm")?;
    let works = [article(1)?, article(2)?];
    let mut options = inspect(&xml)?;
    assert!(!options.citation.authors && options.bibliography.authors);
    options.citation.prefix = "[".into();
    options.citation.suffix = "]".into();
    options.citation.delimiter = " & ".into();
    options.citation.superscript = true;
    options.page_range = "expanded".into();
    let result = output(&apply(&xml, &options)?, &works)?;
    assert_eq!(plain(&result.citations[0]), "[1 & 2]");
    assert!(
        result.citations[0]
            .iter()
            .any(|span| span.superscript && span.text.contains('1'))
    );
    assert!(result.bibliography[0].iter().all(|span| !span.superscript));
    assert!(plain(&result.bibliography[0]).contains("149"));
    let apa = draft("apa")?;
    let mut options = inspect(&apa)?;
    assert!(options.citation.authors);
    options.citation.et_al_min = 4;
    options.citation.et_al_use_first = 2;
    let result = output(&apply(&apa, &options)?, &works[..1])?;
    assert!(plain(&result.citations[0]).contains("Orchid"));
    assert!(plain(&result.bibliography[0]).contains("Garnet"));
    Ok(())
}

#[test]
fn disabling_doi_allows_url_fallback_and_both_can_be_restored() -> Test {
    for family in [
        "nlm-citation-sequence",
        "apa",
        "american-medical-association",
        "elsevier-with-titles",
    ] {
        let original = draft(family)?;
        let mut options = inspect(&original)?;
        let works = [article(1)?];
        assert!(plain(&output(&original, &works)?.bibliography[0]).contains("fake.42"));
        options.doi = Some(false);
        let first = apply(&original, &options)?;
        let entry = plain(&output(&first, &works)?.bibliography[0]);
        assert!(
            !entry.contains("fake.42") && entry.contains("example.org"),
            "{family}: {entry}"
        );
        options.url = Some(false);
        let second = apply(&first, &options)?;
        let entry = plain(&output(&second, &works)?.bibliography[0]);
        assert!(
            !entry.contains("example.org") && !entry.contains("fake.42"),
            "{family}: {entry}"
        );
        assert_eq!(apply(&second, &inspect(&original)?)?, original);
    }
    Ok(())
}

#[test]
fn unknown_macros_and_impersonation_are_read_only() -> Test {
    let xml = draft("apa")?;
    let options = inspect(&xml)?;
    for untrusted in [
        xml.replace(r#"variable="title""#, r#"variable="note""#),
        xml.replace(
            "<citation ",
            r#"<macro name="foreign"><text value="x"/></macro><citation "#,
        ),
        xml.replace("page-range-format=\"expanded\"", "foreign-setting=\"true\""),
        BUILTINS[6].to_owned(),
    ] {
        assert!(inspect(&untrusted).is_err());
        assert!(apply(&untrusted, &options).is_err());
    }
    Ok(())
}

#[test]
fn invalid_or_unsupported_edits_are_rejected() -> Test {
    let xml = draft("sist02")?;
    let options = inspect(&xml)?;
    assert!(options.doi.is_none());
    for change in [
        |o: &mut Options| o.citation.prefix = "\n".into(),
        |o: &mut Options| o.bibliography.delimiter = ".".repeat(65),
        |o: &mut Options| o.doi = Some(true),
        |o: &mut Options| o.page_range = "broken".into(),
        |o: &mut Options| o.bibliography.et_al_min = 3,
        |o: &mut Options| {
            o.citation.et_al_min = 3;
            o.citation.et_al_use_first = 1;
        },
        |o: &mut Options| {
            o.bibliography.et_al_min = 3;
            o.bibliography.et_al_use_first = 3;
        },
    ] {
        let mut edited = options.clone();
        change(&mut edited);
        assert!(apply(&xml, &edited).is_err());
    }
    Ok(())
}

#[test]
fn removing_a_default_and_restoring_it_is_byte_exact_after_saving() -> Test {
    let temp = tempfile::tempdir()?;
    let mut catalog = Catalog::open(temp.path())?;
    let draft = catalog.draft(
        "http://www.zotero.org/styles/nlm-citation-sequence",
        "Stored draft",
    )?;
    let original = draft.xml.replace("<info>", "<info><!-- preserve this -->");
    let before = inspect(&original)?;
    let mut options = before.clone();
    options.page_range.clear();
    options.bibliography.et_al_min = 0;
    options.bibliography.et_al_use_first = 0;
    options.url = Some(false);
    options.journal_short = false;
    options.citation.prefix = "\"><text variable=\"note\"/>".into();
    let first = apply(&original, &options)?;
    assert!(
        first.contains("<!-- preserve this -->") && !first.contains(r#"<text variable="note"/>"#)
    );
    catalog.apply(catalog.stage_edit(&first)?, false)?;
    let mut reopened = Catalog::open(temp.path())?;
    let saved = reopened.resolve(&draft.info.id)?.xml;
    assert_eq!(inspect(&saved)?, options);
    let entry = plain(&output(&saved, &[article(1)?])?.bibliography[0]);
    assert!(
        entry.contains("Garnet") && entry.contains("fake.42") && !entry.contains("et al."),
        "{entry}"
    );
    let restored = apply(&saved, &before)?;
    let changed = reopened.stage_edit(&restored)?;
    reopened.apply(changed, true)?;
    assert!(
        reopened.resolve(&draft.info.id)?.xml == original,
        "Expected exact original bytes after restoration"
    );
    Ok(())
}

#[test]
fn disabling_url_alone_keeps_doi_and_hides_only_the_url_branch() -> Test {
    for family in FAMILIES {
        let xml = draft(family)?;
        let mut options = inspect(&xml)?;
        options.url = Some(false);
        let revised = apply(&xml, &options)?;
        assert_eq!(inspect(&revised)?, options);
        let mut work = article(1)?;
        work.bibliography.doi = None;
        let body = plain(&output(&revised, &[work])?.bibliography[0]);
        assert!(!body.contains("example.org"), "{family}: {body}");
        if options.doi.is_some() && family != "nature" {
            let body = plain(&output(&revised, &[article(1)?])?.bibliography[0]);
            assert!(body.contains("fake.42"), "{family}: {body}");
        }
    }
    Ok(())
}
