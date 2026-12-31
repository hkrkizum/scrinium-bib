//! Public CSL JSON keeps the source spelling and omits local data.
use reference_citation::quarto::{prepare, prepare_published, valid_key};
use reference_domain::{
    Author, Bibliography, CitationKey, MetadataField, Reference, ReferenceId, ReferenceKind as K,
};
use serde_json::{Value, json};
use std::{fs, thread};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn work(id: i64, key: &str) -> Test<Reference> {
    Ok(Reference {
        id: ReferenceId(id),
        citation_key: CitationKey::new(key).ok_or("test key")?,
        bibliography: Bibliography {
            kind: K::JournalArticle,
            title: "PHQ-9, HAM-D and \u{3ba}".into(),
            authors: vec![
                Author::Person {
                    family: "\u{5c71}\u{7530}".into(),
                    given: "\u{592a}\u{90ce}".into(),
                },
                Author::Organization("Acme Group, Inc.".into()),
            ],
            year: Some(2024),
            container_title: Some("Journal of Fiction".into()),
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
fn csl_public_fields_and_dates_are_preserved_without_locators_or_local_data() -> Test {
    let mut r = work(48, "study2024b")?;
    r.bibliography.doi = Some("HTTPS://DOI.org/10.1234/A23.Z".into());
    r.bibliography.pmid = Some("00123".into());
    r.bibliography.abstract_text = Some("PRIVATE".into());
    for (k, v) in [
        ("publication-date", "2024 Feb 29"),
        ("journal-abbreviation", "J Fict"),
        ("language", "jpn"),
        ("pages", "100-103"),
        ("volume", "12"),
        ("issue", "2"),
        ("issn", "1234-5678"),
        ("url", "https://example.org/doc"),
        ("access-date", "20250324"),
        ("PMID", "PRIVATE"),
        ("doi", "PRIVATE"),
        ("research-notes", "PRIVATE"),
        ("notes", "PRIVATE"),
        ("keyword", "PRIVATE"),
        ("tag", "PRIVATE"),
        ("file-attachments", "PRIVATE"),
        ("locator", "PRIVATE"),
        ("citation", "PRIVATE"),
        ("manuscript", "PRIVATE"),
        ("PRIVATE", "PRIVATE"),
    ] {
        add(&mut r, k, v);
    }
    r.bibliography.metadata.push(MetadataField {
        name: "editor".into(),
        value: "PRIVATE".into(),
        author: Some(0),
    });
    let export = prepare(&[r])?;
    assert!(export.errors().is_empty());
    assert!(export.warnings().iter().any(|w| {
        w.id == ReferenceId(48)
            && w.message.starts_with("Omitted fields: ")
            && w.message.contains("research-notes")
            && w.message.contains("abstract")
    }));
    assert!(!format!("{export:?}").contains("PRIVATE"));
    let data: Value = serde_json::from_str(export.json())?;
    assert_eq!(
        data,
        json!([{
            "id": "study2024b",
            "type": "article-journal",
            "title": "PHQ-9, HAM-D and \u{3ba}",
            "author": [{"family":"\u{5c71}\u{7530}", "given":"\u{592a}\u{90ce}"}, {"literal":"Acme Group, Inc."}],
            "issued":{"date-parts":[[2024,2,29]]},
            "container-title":"Journal of Fiction",
            "container-title-short":"J Fict",
            "language":"ja",
            "page":"100-103",
            "volume":"12",
            "issue":"2",
            "ISSN":"1234-5678",
            "DOI":"10.1234/A23.Z",
            "PMID":"00123",
            "URL":"https://example.org/doc",
            "accessed":{"date-parts":[[2025,3,24]]},
        }])
    );
    Ok(())
}

#[test]
fn key_rules_match_plain_citation_copy_without_silent_rewrites() -> Test {
    for key in ["a", "A.b_c-1", "study:1", "test/one", "_ref"] {
        assert!(valid_key(key), "{key}");
    }
    for bad in [
        "\u{5c71}\u{7530}2024",
        "",
        "a b",
        "a\n",
        "a--b",
        "end.",
        "fig-1",
        "tbl-test",
        "eq-x",
        "sec-1",
        "@name",
        "a{b}",
        ";abc",
        "a,b",
        "a;b",
        "a]",
        "-foo",
        "a@b",
    ] {
        assert!(!valid_key(bad), "{bad}");
    }
    let mut blank = work(2, "good")?;
    blank.bibliography.title = "   ".into();
    let export = prepare_published(
        &[
            work(1, "key")?,
            blank,
            work(3, "key")?,
            work(4, "broken;")?,
            work(4, "ok")?,
        ],
        Format::CslJson,
    )?;
    let errors = export.errors();
    for (id, msg) in [
        (1, "Duplicate Quarto key"),
        (2, "Missing title"),
        (3, "Duplicate Quarto key"),
        (4, "Invalid Quarto key"),
        (4, "Duplicate reference"),
    ] {
        assert!(
            errors
                .iter()
                .any(|w| w.id == ReferenceId(id) && w.message == msg)
        );
    }
    let tmp = tempfile::tempdir()?;
    assert!(export.save(&tmp.path().join("references.json")).is_err());
    assert_eq!(fs::read_dir(tmp.path())?.count(), 0);
    assert!(prepare(&[]).is_err());
    Ok(())
}

#[test]
fn all_kinds_serialize_and_inexact_types_are_reviewable() -> Test {
    let mut works = Vec::new();
    for (i, &kind) in K::ALL.iter().enumerate() {
        let mut r = work(i as i64 + 1, &format!("source{i}"))?;
        r.bibliography.kind = kind;
        works.push(r);
    }
    let export = prepare(&works)?;
    assert!(export.errors().is_empty());
    let data: Vec<Value> = serde_json::from_str(export.json())?;
    assert_eq!(data.len(), works.len());
    for (row, r) in data.iter().zip(&works) {
        assert_eq!(row["id"], r.citation_key.as_str());
        let shape = row["type"].as_str().ok_or("missing type")?;
        match r.bibliography.kind {
            K::Dataset => assert_eq!(shape, "dataset"),
            K::ComputerProgram => assert_eq!(shape, "software"),
            K::Chapter => assert_eq!(shape, "chapter"),
            K::MagazineArticle => assert_eq!(shape, "article-magazine"),
            K::Book => assert_eq!(shape, "book"),
            K::ConferencePaper => assert_eq!(shape, "paper-conference"),
            K::DictionaryEntry => assert_eq!(shape, "entry-dictionary"),
            K::Other => assert!(
                export
                    .warnings()
                    .iter()
                    .any(|w| w.id == r.id && w.message == "Approximate type: document")
            ),
            _ => assert!(!shape.is_empty()),
        }
    }
    Ok(())
}

#[test]
fn editors_keep_order_and_titles_and_dates_have_deterministic_precedence() -> Test {
    let mut chapter = work(1, "sourceA")?;
    chapter.bibliography.kind = K::Chapter;
    chapter.bibliography.container_title = None;
    chapter.bibliography.doi = Some("file:///PRIVATE".into());
    for (k, v) in [
        ("editor", "Family, Given"),
        ("editor", "Acme, Inc.,"),
        ("translator", "Institution"),
        ("book-title", "Imaginary Book"),
        ("isbn", "9780000000000"),
        ("publisher", "Publisher"),
        ("publisher", "Alternative"),
        ("place", "Place"),
        ("print-date", "2025-04"),
        ("publication-date", "2024-01-02"),
        ("url", "https://name:PRIVATE@example.org/doc"),
    ] {
        add(&mut chapter, k, v);
    }
    let mut b = work(2, "sourceB")?;
    add(&mut b, "publication-date", "2024-02-30");
    add(&mut b, "url", "file:///PRIVATE");
    let export = prepare(&[chapter, b])?;
    let rows: Vec<Value> = serde_json::from_str(export.json())?;
    let a = &rows[0];
    assert_eq!(
        a["editor"],
        json!([{"family":"Family","given":"Given"},{"literal":"Acme, Inc."}])
    );
    assert_eq!(a["translator"], json!([{"literal":"Institution"}]));
    assert_eq!(a["container-title"], "Imaginary Book");
    assert_eq!(a["publisher"], "Publisher");
    assert_eq!(a["publisher-place"], "Place");
    assert_eq!(a["issued"], json!({"date-parts":[[2025,4]]}));
    assert_eq!(rows[1]["issued"], json!({"date-parts":[[2024]]}));
    assert!(!format!("{export:?}").contains("PRIVATE"));
    for (id, msg) in [
        (1, "Invalid DOI"),
        (1, "Multiple values: publisher"),
        (2, "Unsafe or invalid URL"),
        (2, "Invalid publication date"),
    ] {
        assert!(
            export
                .warnings()
                .iter()
                .any(|w| w.id == ReferenceId(id) && w.message == msg),
            "{msg}"
        );
    }
    Ok(())
}

#[test]
fn export_is_an_immutable_snapshot_that_refuses_overwrite_and_concurrent_replacement() -> Test {
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("references.json");
    let mut data = [work(1, "one")?];
    let first = prepare(&data)?;
    data[0].bibliography.title = "Corrected".into();
    let second = prepare(&data)?;
    assert_ne!(first.json(), second.json());
    assert!(!path.exists());
    assert!(first.save(&tmp.path().join("smoke.qmd")).is_err());
    assert!(first.save(&tmp.path().join("absent/missing.json")).is_err());
    assert_eq!(fs::read_dir(tmp.path())?.count(), 0);
    let saved = thread::scope(|s| {
        let a = s.spawn(|| first.save(&path));
        let b = s.spawn(|| second.save(&path));
        let a = a.join().map_err(|_| "first writer failed")?;
        let b = b.join().map_err(|_| "second writer failed")?;
        assert_ne!(a.is_ok(), b.is_ok());
        Ok::<_, &str>(if a.is_ok() {
            first.json()
        } else {
            second.json()
        })
    })?;
    assert_eq!(fs::read_to_string(&path)?, saved);
    assert!(first.save(&path).is_err());
    assert_eq!(fs::read_to_string(&path)?, saved);
    assert_eq!(fs::read_dir(tmp.path())?.count(), 1);
    Ok(())
}

#[test]
fn source_field_policy_covers_raw_dates_names_urls_and_scalar_fields() {
    use reference_citation::quarto::public_field;
    for name in [
        "editor",
        "series-editor",
        "publisher",
        "book-title",
        "conference-date",
        "url",
        "access-date",
        "print-date",
        "publication-date",
        "epub-date",
        "language",
        "pmcid",
        "journal-abbreviation",
        "pages",
    ] {
        assert!(public_field(name), "{name}");
    }
    for name in [
        "",
        "Editor",
        "keyword",
        "attachment",
        "file-attachments",
        "notes",
        "research-notes",
        "abstract",
        "affiliation",
        "record-number",
        "locator",
        "custom-private-field",
    ] {
        assert!(!public_field(name), "{name}");
    }
}

#[test]
fn plain_keys_do_not_collide_with_quarto_cross_references() {
    for prefix in [
        "FIG", "Tbl", "lst", "sec", "eq", "nte", "wrn", "cau", "tip", "imp", "prf", "rem", "sol",
        "thm", "lem", "cor", "prp", "cnj", "def", "exm", "exr", "alg",
    ] {
        assert!(!valid_key(&format!("{prefix}-A")), "{prefix}");
        assert!(valid_key(&format!("{prefix}_A")), "{prefix}");
        assert!(valid_key(&format!("{prefix}1")), "{prefix}");
    }
    for ch in ":.#$%&-+?<>~/".chars() {
        assert!(valid_key(&format!("study{ch}2024")));
        assert!(!valid_key(&format!("study{ch}{ch}2024")));
    }
}

use reference_citation::quarto::{Format, prepare_as};

#[test]
fn bib_formats_match_the_csl_key_set_and_public_record_order() -> Test {
    let mut r = work(48, "study2024b")?;
    r.bibliography.doi = Some("https://doi.org/10.1234/A_B".into());
    r.bibliography.abstract_text = Some("PRIVATE".into());
    for (key, value) in [
        ("publication-date", "2024 Feb 29"),
        ("research-notes", "PRIVATE"),
        ("file-attachments", "PRIVATE"),
        ("keyword", "PRIVATE"),
        ("url", "https://example.org/a_b?q=2&n=3#top"),
        ("pages", "12-19"),
        ("issue", "7"),
    ] {
        add(&mut r, key, value);
    }
    let mut chapter = work(49, "chapter:1")?;
    chapter.bibliography.kind = K::Chapter;
    chapter.bibliography.container_title = Some("Imaginary Book".into());
    add(&mut chapter, "editor", "Team A and B,");
    add(&mut chapter, "place", "Place");
    let works = [r, chapter];
    let csl = prepare_as(&works, Format::CslJson)?;
    assert_eq!(prepare(&works)?.json(), csl.content());
    let rows: Vec<Value> = serde_json::from_str(csl.content())?;
    for fmt in [Format::BibLaTex, Format::BibTex] {
        let export = prepare_as(&works, fmt)?;
        assert_eq!(export.format(), fmt);
        assert_eq!(fmt.extension(), "bib");
        assert!(export.errors().is_empty());
        assert!(!format!("{export:?}").contains("PRIVATE"));
        assert!(
            export
                .warnings()
                .iter()
                .any(|w| w.message.contains("research-notes"))
        );
        let bib = export.content();
        let records = reference_import::parse(reference_import::Format::BibTex, bib.as_bytes())?;
        assert_eq!(records.len(), rows.len());
        for ((entry, row), work) in records.iter().zip(&rows).zip(&works) {
            assert_eq!(entry.key.as_deref(), row["id"].as_str());
            assert_eq!(entry.work.title, work.bibliography.title);
            assert_eq!(entry.work.authors, work.bibliography.authors);
            assert_eq!(entry.work.year, work.bibliography.year);
            assert_eq!(
                entry.work.container_title,
                work.bibliography.container_title
            );
            assert_eq!(entry.work.doi.as_deref(), row["DOI"].as_str());
        }
        for needle in [
            "@article{study2024b,",
            "title = {{PHQ-9, HAM-D and \u{3ba}}}",
            "doi = {10.1234/A_B}",
            "url = {https://example.org/a_b?q=2&n=3#top}",
            "number = {7}",
            "@incollection{chapter:1,",
            "booktitle = {{Imaginary Book}}",
            "editor = {{Team A and B}}",
        ] {
            assert!(bib.contains(needle), "{needle} in {bib}");
        }
        if fmt == Format::BibLaTex {
            assert!(bib.contains("date = {2024-02-29}"));
            assert!(bib.contains("journaltitle = {{Journal of Fiction}}"));
            assert!(bib.contains("location = {Place}"));
        } else {
            assert!(bib.contains("year = {2024}"));
            assert!(bib.contains("journal = {{Journal of Fiction}}"));
            assert!(bib.contains("address = {Place}"));
            assert!(
                export
                    .warnings()
                    .iter()
                    .any(|w| w.message.contains("date precision"))
            );
        }
    }
    Ok(())
}

#[test]
fn bib_tokens_cannot_inject_new_entries_or_commands() -> Test {
    let mut r = work(2, "article")?;
    r.bibliography.title = "A \\\\input{bad} & 50% $ ~ ^ # _ }\n@misc{extra".into();
    r.bibliography.doi = Some(r"10.1234/x}\input{PRIVATE}".into());
    add(&mut r, "url", "https://example.org/}PRIVATE");
    for fmt in [Format::BibLaTex, Format::BibTex] {
        let export = prepare_as(std::slice::from_ref(&r), fmt)?;
        let bib = export.content();
        assert!(!bib.contains("PRIVATE"));
        assert!(!bib.contains(r"\input"));
        assert!(!bib.contains("\n@misc"));
        assert!(bib.contains(r"\textbackslash{}input\{bad\} \& 50\% \$ \textasciitilde{} \textasciicircum{} \# \_ \} @misc\{extra"));
        for field in ["DOI", "URL"] {
            assert!(export.warnings().iter().any(|w| w.message.contains(field)));
        }
    }
    Ok(())
}

#[test]
fn bib_formats_require_safe_unique_keys_and_fresh_bib_paths() -> Test {
    let works = [work(1, "Key")?, work(2, "key")?];
    assert!(prepare(&works)?.errors().is_empty());
    assert_eq!(prepare_as(&works, Format::BibTex)?.errors().len(), 2);
    for fmt in [Format::BibLaTex, Format::BibTex] {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("references.BIB");
        let invalid = prepare_published(&[work(3, "key%1")?], fmt)?;
        assert!(!invalid.errors().is_empty());
        assert!(invalid.save(&path).is_err());
        let good = prepare_as(&works[..1], fmt)?;
        assert!(good.save(&dir.path().join("references.json")).is_err());
        assert!(!path.exists());
        good.save(&path)?;
        assert!(good.save(&path).is_err());
        assert_eq!(fs::read_to_string(&path)?, good.content());
        assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    }
    Ok(())
}

#[test]
fn bib_type_fallbacks_and_dropped_fields_are_reported() -> Test {
    let mut works = Vec::new();
    for (i, &kind) in K::ALL.iter().enumerate() {
        let mut r = work(i as i64 + 1, &format!("source{i}"))?;
        r.bibliography.kind = kind;
        add(&mut r, "jurisdiction", "Example");
        works.push(r);
    }
    for fmt in [Format::BibLaTex, Format::BibTex] {
        let export = prepare_as(&works, fmt)?;
        let bib = export.content();
        assert_eq!(bib.matches("\n}").count(), works.len());
        assert!(export.errors().is_empty());
        assert!(bib.contains("@inproceedings{"));
        assert!(bib.contains("@proceedings{"));
        assert!(bib.contains(if fmt == Format::BibLaTex {
            "@report{"
        } else {
            "@techreport{"
        }));
        for work in &works {
            let warned = |text: &str| {
                export
                    .warnings()
                    .iter()
                    .any(|w| w.id == work.id && w.message.contains(text))
            };
            assert!(warned("jurisdiction"));
            if bib.contains(&format!("@misc{{{},", work.citation_key.as_str())) {
                assert!(warned("Approximate type: misc"));
            }
        }
    }
    Ok(())
}

#[test]
fn legacy_keys_get_the_same_ascii_alias_in_each_format_and_collisions_block_export() -> Test {
    use reference_citation::quarto::{Format, prepare_as};
    let original = "\u{5c71}\u{7530}2024";
    let alias = "q266d8055c0b1dd795";
    let item = work(1, original)?;
    for format in [Format::CslJson, Format::BibTex, Format::BibLaTex] {
        let export = prepare_as(&[work(2, "adams")?, item.clone()], format)?;
        assert!(export.errors().is_empty());
        assert!(
            export
                .warnings()
                .iter()
                .any(|w| w.id == item.id && w.message == "Quarto key alias")
        );
        if format == Format::CslJson {
            let data: Value = serde_json::from_str(export.json())?;
            assert_eq!(data[1]["id"], alias);
            assert_eq!(data[1]["author"][0]["family"], "\u{5c71}\u{7530}");
        } else {
            assert!(export.content().contains(&format!("@article{{{alias},")));
        }
        let conflict = prepare_as(&[item.clone(), work(2, alias)?], format)?;
        assert_eq!(
            conflict
                .errors()
                .iter()
                .filter(|w| w.message == "Duplicate Quarto key")
                .count(),
            2
        );
    }
    assert_eq!(item.citation_key.as_str(), original);
    Ok(())
}

#[test]
fn article_numbers_never_become_journal_issues_or_pages() -> Test {
    for issue in [None, Some("3")] {
        for page in [None, Some("85-90")] {
            for article in [None, Some("e12345")] {
                let mut r = work(1, "study")?;
                let fields = [
                    ("issue", issue),
                    ("pages", page),
                    ("article-number", article),
                ];
                for (key, value) in fields {
                    if let Some(value) = value {
                        add(&mut r, key, value);
                    }
                }
                let works = [r];
                let csl = prepare(&works)?;
                let rows: Vec<Value> = serde_json::from_str(csl.content())?;
                assert_eq!(rows[0]["issue"].as_str(), issue);
                assert_eq!(rows[0]["page"].as_str(), page);
                assert_eq!(rows[0]["number"].as_str(), article);
                assert!(csl.warnings().is_empty());

                for format in [Format::BibTex, Format::BibLaTex] {
                    let output = prepare_as(&works, format)?;
                    let bib = output.content();
                    assert!(!bib.contains("number = {e12345}"), "{bib}");
                    assert_eq!(bib.contains("eid = {e12345}"), article.is_some());
                    let warning = if format == Format::BibTex {
                        "BibTeX article number extension"
                    } else {
                        "BibLaTeX article number compatibility"
                    };
                    assert_eq!(
                        output.warnings().iter().any(|w| w.message == warning),
                        article.is_some()
                    );
                    let records =
                        reference_import::parse(reference_import::Format::BibTex, bib.as_bytes())?;
                    for (key, value) in fields {
                        let found = records[0]
                            .work
                            .metadata
                            .iter()
                            .filter(|f| f.name == key)
                            .map(|f| f.value.as_str())
                            .collect::<Vec<_>>();
                        assert_eq!(found, value.as_slice(), "{key} in {bib}");
                    }
                }
            }
        }
    }
    let mut report = work(2, "report")?;
    report.bibliography.kind = K::Report;
    add(&mut report, "report-number", "TR17");
    for format in [Format::BibTex, Format::BibLaTex] {
        let output = prepare_as(std::slice::from_ref(&report), format)?;
        assert!(output.content().contains("number = {TR17}"));
        assert!(!output.content().contains("eid = "));
    }
    Ok(())
}

#[test]
fn integrity_bib_verbatim_identifiers_round_trip_without_tex_changes() -> Test {
    use reference_citation::quarto::{Format, prepare_as};
    let src = br#"@article{A,title={A~test},doi={10.1000/a~b},url={https://example.org/~kai/?k=a&b=%20_1#f}}"#;
    let mut r = work(1, "A")?;
    r.bibliography = reference_import::parse(reference_import::Format::BibTex, src)?
        .remove(0)
        .work;
    assert_eq!(r.bibliography.title, "A test");
    assert_eq!(r.bibliography.doi.as_deref(), Some("10.1000/a~b"));
    let url = |b: &Bibliography| {
        b.metadata
            .iter()
            .find(|f| f.name == "url")
            .map(|f| f.value.clone())
    };
    assert_eq!(
        url(&r.bibliography).as_deref(),
        Some("https://example.org/~kai/?k=a&b=%20_1#f")
    );
    for fmt in [Format::BibTex, Format::BibLaTex] {
        let output = prepare_as(std::slice::from_ref(&r), fmt)?;
        let roundtrip = reference_import::parse(
            reference_import::Format::BibTex,
            output.content().as_bytes(),
        )?
        .remove(0)
        .work;
        assert_eq!(roundtrip.doi, r.bibliography.doi);
        assert_eq!(url(&roundtrip), url(&r.bibliography));
    }
    Ok(())
}

#[test]
fn unsafe_ascii_and_reserved_spellings_get_the_same_portable_alias_in_every_output() -> Test {
    use reference_citation::quarto::citation_key;
    for original in [
        "U.S.-Department-of-Health2024",
        "A,B",
        "fig-A",
        "bad--name",
        "x%1",
    ] {
        let saved = work(1, original)?;
        let alias = citation_key(original);
        assert!(valid_key(&alias) && alias.chars().all(|c| c.is_ascii_alphanumeric()));
        assert_ne!(alias, original);
        for fmt in [Format::CslJson, Format::BibLaTex, Format::BibTex] {
            let export = prepare_as(std::slice::from_ref(&saved), fmt)?;
            assert!(export.errors().is_empty());
            assert!(
                export
                    .warnings()
                    .iter()
                    .any(|w| w.message == "Quarto key alias")
            );
            assert!(export.content().contains(alias.as_ref()));
            let conflict = prepare_as(&[saved.clone(), work(2, alias.as_ref())?], fmt)?;
            assert!(
                conflict
                    .errors()
                    .iter()
                    .any(|w| w.message == "Duplicate Quarto key")
            );
        }
        assert_eq!(saved.citation_key.as_str(), original);
    }
    Ok(())
}

#[test]
fn all_bibliography_formats_use_permanent_ids_even_for_colliding_source_aliases() -> Test {
    use reference_citation::quarto::{Format, prepare_as};
    let mut works = [
        work(1, "\u{5c71}\u{7530}2024")?,
        work(2, "q266d8055c0b1dd795")?,
    ];
    for (index, r) in works.iter_mut().enumerate() {
        r.citation_key = r.citation_key.clone().with_token([index as u8; 16]);
    }
    for format in [Format::CslJson, Format::BibTex, Format::BibLaTex] {
        let export = prepare_as(&works, format)?;
        assert!(export.errors().is_empty());
        for r in &works {
            assert!(export.content().contains(r.citation_key.publication()));
            assert!(!export.content().contains(r.citation_key.as_str()));
        }
    }
    Ok(())
}
