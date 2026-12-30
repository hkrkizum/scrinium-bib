use hayagriva::types::{Date, EntryType as T, PersonRole};
use reference_citation::mapping::{Mapping, classification, entry};
use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind as K,
};
use reference_import::{Format, parse};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn reference(kind: K) -> TestResult<Reference> {
    Ok(Reference {
        id: ReferenceId(42),
        citation_key: CitationKey::new("fable2024b").ok_or("test key")?,
        bibliography: Bibliography {
            kind,
            title: "The imaginary atlas?".into(),
            authors: vec![Author::Organization("Invented Archives, Inc.".into())],
            year: Some(2024),
            container_title: None,
            doi: None,
            pmid: None,
            abstract_text: None,
            metadata: Vec::new(),
        },
    })
}

fn add(r: &mut Reference, name: &str, value: &str) {
    r.bibliography.metadata.push(MetadataField {
        name: name.into(),
        value: value.into(),
        author: None,
    });
}

#[test]
fn all_types_have_an_explicit_policy_and_eight_core_shapes() -> TestResult {
    assert_eq!(K::ALL.len(), 71);
    for &kind in K::ALL {
        let mut warnings = Vec::new();
        let item = entry(&reference(kind)?, &mut warnings)?;
        match classification(kind) {
            Mapping::Direct(target) => assert!(!target.is_empty()),
            Mapping::Approximate(target) => {
                assert!(warnings.iter().any(|w| w.message.contains(target)))
            }
            Mapping::Unsupported => {
                assert!(warnings.iter().any(|w| w.message.contains("Unsupported")));
                assert_eq!(item.entry_type(), &T::Misc);
            }
        }
    }
    for (kind, expected, native, parent) in [
        (
            K::JournalArticle,
            "article-journal",
            T::Article,
            Some(T::Periodical),
        ),
        (K::Book, "book", T::Book, None),
        (K::Chapter, "chapter", T::Chapter, Some(T::Book)),
        (
            K::ConferencePaper,
            "paper-conference",
            T::Article,
            Some(T::Proceedings),
        ),
        (K::Thesis, "thesis", T::Thesis, None),
        (K::Report, "report", T::Report, None),
        (K::WebPage, "webpage", T::Web, Some(T::Web)),
        (K::Preprint, "article", T::Article, Some(T::Repository)),
    ] {
        let mut r = reference(kind)?;
        r.bibliography.container_title = Some("Imaginary Collection".into());
        add(&mut r, "repository", "Fictional Repository");
        assert_eq!(classification(kind), Mapping::Direct(expected));
        let item = entry(&r, &mut vec![])?;
        assert_eq!(item.entry_type(), &native);
        assert_eq!(
            item.parents().first().map(|p| p.entry_type()),
            parent.as_ref()
        );
    }
    Ok(())
}

#[test]
fn fictional_nbib_keeps_author_order_journal_forms_dates_and_identifiers_private_fields_omitted()
-> TestResult {
    let input = b"PMID- 00000042\nTI  - Fictional moons and PHQ-9\nFAU - Rowan, Mira\nAU  - Rowan M\nAD  - PRIVATE address\nFAU - Ember, Fern\nCN  - Fictional Library, Inc.\nDP  - 2024 Apr 15\nDEP - 20231012\nTA  - J Imag Sky\nJT  - Journal of Imaginary Skies\nVI  - 8\nIP  - 3\nPG  - 142-149\nLID - 10.0000/imaginary.42 [doi]\nAB  - PRIVATE abstract\n";
    let mut r = reference(K::JournalArticle)?;
    r.bibliography = parse(Format::Nbib, input)?.remove(0).work;
    for key in [
        "notes",
        "research-notes",
        "raw",
        "tag",
        "attachment",
        "email",
        "author-id",
        "unknown",
    ] {
        add(&mut r, key, "PRIVATE");
    }
    add(&mut r, "article-number", "e123");
    r.bibliography.metadata.push(MetadataField {
        name: "url".into(),
        value: "https://example.invalid/PRIVATE".into(),
        author: Some(1),
    });
    let before = r.clone();
    let mut warnings = vec![];
    let item = entry(&r, &mut warnings)?;
    assert_eq!(r, before);
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(item.key(), "42");
    let people = item.authors().ok_or("authors")?;
    assert_eq!(
        people.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(),
        ["Rowan", "Ember", "Fictional Library, Inc."]
    );
    assert_eq!(people[0].given_name.as_deref(), Some("Mira"));
    assert!(people[2].is_institutional());
    let title = item.parents()[0].title().ok_or("title")?;
    assert_eq!(title.value.to_str(), "Journal of Imaginary Skies");
    assert_eq!(title.short.as_ref().ok_or("short")?.to_str(), "J Imag Sky");
    assert_eq!(item.date(), Some(&"2024-04-15".parse::<Date>()?));
    assert_eq!(item.doi(), Some("10.0000/imaginary.42"));
    assert_eq!(item.pmid(), Some("00000042"));
    assert_eq!(item.volume().ok_or("volume")?.to_string(), "8");
    assert_eq!(item.issue().ok_or("issue")?.to_string(), "3");
    assert_eq!(
        item.page_range()
            .ok_or("pages")?
            .as_typed()
            .and_then(|p| p.first())
            .map(ToString::to_string)
            .as_deref(),
        Some("142")
    );
    assert_eq!(item.keyed_serial_number("serial"), Some("e123"));
    assert!(!format!("{item:?}{warnings:?}").contains("PRIVATE"));
    Ok(())
}

#[test]
fn reports_incomplete_metadata_and_never_uses_accepted_date_as_issued() -> TestResult {
    let mut r = reference(K::JournalArticle)?;
    r.bibliography.year = None;
    r.bibliography.authors.clear();
    add(&mut r, "accepted-date", "2023-08-01");
    add(&mut r, "url", "file:///PRIVATE.pdf");
    let mut warnings = vec![];
    let item = entry(&r, &mut warnings)?;
    assert!(item.url().is_none() && item.date_any().is_none());
    assert!(!format!("{item:?}{warnings:?}").contains("PRIVATE"));
    for needle in ["author", "year", "container", "abbreviation", "URL"] {
        assert!(
            warnings
                .iter()
                .any(|w| w.id == r.id && w.message.contains(needle)),
            "{warnings:?}"
        );
    }
    r.bibliography.container_title = Some("Imaginary Archives".into());
    add(&mut r, "journal-abbreviation", "Imag Arch");
    add(&mut r, "journal-abbreviation", "Other Arch");
    add(&mut r, "epub-date", "20240229");
    warnings.clear();
    let item = entry(&r, &mut warnings)?;
    assert_eq!(item.date(), Some(&"2024-02-29".parse::<Date>()?));
    assert!(warnings.iter().any(|w| w.message.contains("Ambiguous")));
    add(&mut r, "print-date", "2025-06");
    assert_eq!(
        entry(&r, &mut vec![])?.date(),
        Some(&"2025-06".parse::<Date>()?)
    );
    Ok(())
}

#[test]
fn invalid_dates_and_ranges_do_not_silently_become_full_dates() -> TestResult {
    for date in [
        "2024-02-30",
        "2024 Apr-May",
        "2024-04-03/2024-05-01",
        "2024-04/05",
        "2024-00-00",
        "2024-12-01garbage",
    ] {
        let mut r = reference(K::Book)?;
        add(&mut r, "publication-date", date);
        let mut warnings = vec![];
        assert_eq!(
            entry(&r, &mut warnings)?.date(),
            Some(&Date::from_year(2024))
        );
        assert!(warnings.iter().any(|w| w.message.contains("date")));
    }
    Ok(())
}

#[test]
fn editors_translators_publisher_and_url_have_distinct_roles() -> TestResult {
    let mut r = reference(K::Chapter)?;
    for (key, value) in [
        ("editor", "Maple, Robin"),
        ("editor", "Sage, Ash"),
        ("translator", "Moon, Polaris"),
        ("publisher", "Imaginary Press"),
        ("place", "Moonrise"),
        ("book-title", "Imaginary Atlas"),
        ("url", "https://example.invalid/atlas"),
        ("access-date", "2025-03-07"),
    ] {
        add(&mut r, key, value);
    }
    let item = entry(&r, &mut vec![])?;
    let editors = item.editors().ok_or("editors")?;
    assert_eq!(editors.len(), 2);
    assert_eq!(editors[0].name, "Maple");
    let roles = item.affiliated().ok_or("translator")?;
    assert_eq!(roles[0].role, PersonRole::Translator);
    assert_eq!(roles[0].names[0].name, "Moon");
    let publisher = item.publisher().ok_or("publisher")?;
    assert_eq!(
        publisher.name().ok_or("name")?.value.to_str(),
        "Imaginary Press"
    );
    assert_eq!(
        publisher.location().ok_or("place")?.value.to_str(),
        "Moonrise"
    );
    assert_eq!(
        item.url().ok_or("url")?.visit_date,
        Some("2025-03-07".parse::<Date>()?)
    );
    assert_eq!(
        item.parents()[0].title().ok_or("book")?.value.to_str(),
        "Imaginary Atlas"
    );
    Ok(())
}

#[test]
fn types_keep_source_specific_publication_fields_and_discard_unsafe_urls() -> TestResult {
    let mut r = reference(K::ConferencePaper)?;
    add(&mut r, "conference-name", "Lunar Meeting");
    add(&mut r, "conference-location", "Imaginary Bay");
    add(&mut r, "conference-date", "2023-12-09");
    add(&mut r, "proceedings-title", "Proceedings of Lunar Meetings");
    add(&mut r, "url", "https://PRIVATE@example.invalid");
    let item = entry(&r, &mut vec![])?;
    assert_eq!(item.date(), Some(&Date::from_year(2024)));
    assert_eq!(
        item.parents()[0]
            .title()
            .ok_or("proceedings")?
            .value
            .to_str(),
        "Proceedings of Lunar Meetings"
    );
    let event = &item.parents()[1];
    assert_eq!(event.entry_type(), &T::Conference);
    assert_eq!(event.date(), Some(&"2023-12-09".parse::<Date>()?));
    assert!(item.url().is_none());
    let mut r = reference(K::Thesis)?;
    add(&mut r, "university", "Lunar University");
    add(&mut r, "degree", "Fictional degree");
    let item = entry(&r, &mut vec![])?;
    assert_eq!(
        item.publisher()
            .and_then(|p| p.name())
            .ok_or("school")?
            .value
            .to_str(),
        "Lunar University"
    );
    assert_eq!(
        item.genre().ok_or("degree")?.value.to_str(),
        "Fictional degree"
    );
    let mut r = reference(K::Report)?;
    add(&mut r, "report-number", "L-85");
    add(&mut r, "institution", "Imaginary Institute");
    let item = entry(&r, &mut vec![])?;
    assert_eq!(item.keyed_serial_number("serial"), Some("L-85"));
    assert_eq!(
        item.publisher()
            .and_then(|p| p.name())
            .ok_or("institution")?
            .value
            .to_str(),
        "Imaginary Institute"
    );
    Ok(())
}

#[test]
fn every_mapped_family_reaches_its_declared_csl_branch_without_private_notes() -> TestResult {
    use reference_citation::{Cite, engine::render};
    let mut records = Vec::new();
    let mut group = Vec::new();
    let mut branches = std::collections::BTreeSet::new();
    let mut expected = Vec::new();
    for (index, &kind) in K::ALL.iter().enumerate() {
        let mut r = reference(kind)?;
        r.id = ReferenceId(index as i64 + 1);
        r.citation_key = CitationKey::new(format!("work{index}")).ok_or("test key")?;
        r.bibliography.abstract_text = Some("PRIVATE".into());
        add(&mut r, "notes", "PRIVATE");
        let branch = match classification(kind) {
            Mapping::Direct(code) | Mapping::Approximate(code) => code,
            Mapping::Unsupported => "document",
        };
        branches.insert(branch);
        expected.push(branch);
        group.push(Cite {
            id: r.id,
            page: None,
        });
        records.push(r);
    }
    let mut style = String::from(
        r#"<style xmlns="http://purl.org/net/xbiblio/csl" version="1.0" class="in-text">
        <info><title>Imaginary classification</title><id>urn:synthetic:branches</id></info>
        <citation><layout delimiter=","><text variable="citation-number"/></layout></citation>
        <bibliography><layout><choose>"#,
    );
    for (i, branch) in branches.into_iter().enumerate() {
        let tag = if i == 0 { "if" } else { "else-if" };
        style.push_str(&format!(
            r#"<{tag} type="{branch}"><text value="{branch}"/></{tag}>"#
        ));
    }
    style.push_str(
        r#"<else><text value="unknown"/></else></choose>
        <text variable="abstract"/><text variable="note"/></layout></bibliography></style>"#,
    );
    let result = render(&style, "", &records, &[group])?;
    assert_eq!(result.bibliography.len(), records.len());
    for (i, row) in result.bibliography.iter().enumerate() {
        let text = row.iter().map(|r| r.text.as_str()).collect::<String>();
        assert_eq!(text, expected[i], "{:?}", records[i].bibliography.kind);
    }
    Ok(())
}

#[test]
fn integrity_prefers_explicit_doi_and_keeps_independent_publisher_links() -> TestResult {
    use reference_citation::quarto::{Format, prepare_as};
    let publisher = "https://example.org/article/10.1000/new";
    for stale in [
        "https://doi.org/10.1000/old",
        "http://DX.doi.org/10.1000/old",
        "https://doi.org.:443/10.1000/old?query",
    ] {
        let mut r = reference(K::JournalArticle)?;
        r.bibliography.doi = Some("doi:10.1000/new".into());
        add(&mut r, "url", stale);
        for keep_publisher in [false, true] {
            if keep_publisher {
                add(&mut r, "url", publisher);
            }
            let before = r.clone();
            let mut warnings = Vec::new();
            let item = entry(&r, &mut warnings)?;
            assert_eq!(item.doi(), Some("10.1000/new"));
            assert_eq!(
                item.url().map(|u| u.value.as_str()),
                keep_publisher.then_some(publisher)
            );
            assert!(warnings.iter().any(|w| w.message == "Conflicting DOI URL"));
            for fmt in [Format::CslJson, Format::BibTex, Format::BibLaTex] {
                let export = prepare_as(std::slice::from_ref(&r), fmt)?;
                assert!(!export.content().contains("10.1000/old"));
                assert!(export.content().contains("10.1000/new"));
                assert_eq!(export.content().contains(publisher), keep_publisher);
                assert!(
                    export
                        .warnings()
                        .iter()
                        .any(|w| w.message == "Conflicting DOI URL")
                );
            }
            assert_eq!(r, before);
        }
    }
    Ok(())
}

#[test]
fn integrity_preserves_matching_resolvers_and_distinct_hosts() -> TestResult {
    let mut r = reference(K::JournalArticle)?;
    r.bibliography.doi = Some("HTTPS://DOI.ORG/10.1000/NEW".into());
    for url in [
        "https://doi.org/10.1000/new",
        "https://doi.org.example.org/10.1000/old",
    ] {
        r.bibliography.metadata.clear();
        add(&mut r, "url", url);
        let mut warnings = vec![];
        let item = entry(&r, &mut warnings)?;
        assert_eq!(item.url().map(|u| u.value.as_str()), Some(url));
        assert!(!warnings.iter().any(|w| w.message.contains("Conflicting")));
    }
    Ok(())
}
