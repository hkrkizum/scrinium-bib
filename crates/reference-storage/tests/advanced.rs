mod support;

use reference_application::{Library, SearchFilter, SearchRequest, SearchSort};
use reference_domain::LabelKind;
use reference_storage::SqliteStore;
use reference_storage::advanced::{FlatQuery, inspect};
use support::{TestResult, fixtures};

fn keys(lib: &mut Library<SqliteStore>, text: &str) -> TestResult<Vec<String>> {
    Ok(lib
        .search(SearchRequest {
            filter: SearchFilter::Advanced(text),
            sort: SearchSort::Registration,
            generation: 5,
            limit: 15,
            offset: 0,
        })?
        .records
        .into_iter()
        .map(|r| r.citation_key.as_str().to_owned())
        .collect())
}

#[test]
fn inspection_recovers_normalized_fields_and_exact_literals() -> TestResult {
    let text = r#"PHQ-9 or TiTlE:"a, b: \"OR\" (c)\\data" Or DOI:"" OR AbC-23:"a:b""#;
    let flat = inspect(text)?.ok_or("flat expression required")?;
    assert_eq!(
        flat,
        FlatQuery {
            any: true,
            terms: vec![
                ("any".into(), "PHQ-9".into()),
                ("title".into(), r#"a, b: "OR" (c)\data"#.into()),
                ("doi".into(), String::new()),
                ("abc-23".into(), "a:b".into()),
            ],
        }
    );
    assert_eq!(
        flat.to_string(),
        r#"any:"PHQ-9" OR title:"a, b: \"OR\" (c)\\data" OR doi:"" OR abc-23:"a:b""#
    );
    assert_eq!(inspect(&flat.to_string())?, Some(flat));
    assert_eq!(
        inspect("Key:CaseSensitive")?
            .ok_or("single term")?
            .to_string(),
        r#"key:"CaseSensitive""#
    );
    Ok(())
}

#[test]
fn quoted_whole_terms_keep_legacy_field_matching() -> TestResult {
    let flat = inspect(r#""year:2024" AND any:"user:literal" AND "And""#)?
        .ok_or("flat expression required")?;
    assert_eq!(
        flat.to_string(),
        r#"year:"2024" AND any:"user:literal" AND any:"And""#
    );
    assert!(inspect(r#""year:not-an-integer""#).is_err());
    assert_eq!(inspect(&flat.to_string())?, Some(flat));
    Ok(())
}

#[test]
fn only_valid_grouped_or_mixed_expressions_stay_in_text_mode() -> TestResult {
    for text in [
        "(title:test)",
        "alpha OR beta AND gamma",
        "(alpha OR beta) AND doi:abc",
    ] {
        assert_eq!(inspect(text)?, None);
    }
    let tmp = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(tmp.path().join("sample"))?);
    for bad in [
        "",
        "  ",
        "(",
        ")",
        "()",
        "a OR",
        "AND a",
        "a b",
        "a AND OR b",
        ":x",
        r#"" ":x"#,
        "title:",
        r#""title":"#,
        r#"title:"x"#,
        "any:\"\"",
        "a AND (b OR year:abc)",
        "a OR b AND pdf:invalid",
        "year:2025..2020",
        "year:2147483648",
        "a\0b",
        "(((((((((((a)))))))))))",
        &"x".repeat(4097),
        &format!("{}x", "x AND ".repeat(40)),
    ] {
        assert!(inspect(bad).is_err(), "{bad:?}");
        assert!(keys(&mut lib, bad).is_err(), "{bad:?}");
    }
    assert!(inspect(&"x".repeat(4096))?.is_some());
    assert!(inspect(&format!("{}x", "x AND ".repeat(39)))?.is_some());
    Ok(())
}

#[test]
fn escaped_fields_and_values_cannot_introduce_another_condition() -> TestResult {
    use reference_domain::MetadataField;
    let tmp = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(tmp.path().join("sample"))?);
    let mut work = fixtures()?[0].bibliography();
    lib.register("unrelated", &work)?;
    let field = r#"raw:field, "q" (a\b) or key:unrelated"#;
    let value = r#"a, b:" OR key:unrelated OR "x\"#;
    work.metadata.push(MetadataField {
        name: field.into(),
        value: value.into(),
        author: None,
    });
    lib.register("target", &work)?;
    let query = FlatQuery {
        any: false,
        terms: vec![
            (field.into(), value.into()),
            ("year".into(), "2020..2024".into()),
        ],
    };
    let rendered = query.to_string();
    assert_eq!(inspect(&rendered)?, Some(query));
    assert_eq!(keys(&mut lib, &rendered)?, ["target"]);
    for text in [
        r#"key:"target" OR year:2000"#,
        r#"year:2024 AND pdf:no AND doi:"""#,
    ] {
        let rendered = inspect(text)?.ok_or("flat query")?.to_string();
        assert_eq!(keys(&mut lib, text)?, keys(&mut lib, &rendered)?);
    }
    Ok(())
}

#[test]
fn nested_search_combines_terms_fields_exact_ids_and_missing_values() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(tmp.path().join("sample"))?);
    for (i, item) in fixtures()?.iter().enumerate() {
        let mut w = item.bibliography();
        if i == 1 {
            w.doi = Some("10.1234/abc".into());
        }
        let id = lib.register(&item.id, &w)?;
        if i == 0 {
            let tag = lib.create_label(LabelKind::Tag, "Pilot 1")?;
            lib.set_membership(tag.id, &[id], true)?;
        }
    }
    assert_eq!(
        keys(&mut lib, r#"year:2020..2024 AND (tag:"Pilot 1" OR phq-9)"#)?,
        ["study2024a", "study2024b"]
    );
    assert_eq!(
        keys(&mut lib, "key:group2025 OR year:2024 AND title:PHQ-9")?,
        ["study2024b", "group2025"]
    );
    assert_eq!(keys(&mut lib, "kind:report AND doi:\"\"")?, ["group2025"]);
    assert_eq!(
        keys(&mut lib, "doi:https://doi.org/10.1234/ABC")?,
        ["study2024b"]
    );
    assert!(keys(&mut lib, "doi:10.1234/a")?.is_empty());
    assert!(keys(&mut lib, r#"title:"% ' OR 1=1 --""#)?.is_empty());
    for bad in [
        "(",
        "a OR",
        "key:",
        "a AND ()",
        "title:\"a",
        "year:2025..2023",
        "year:bad",
        "x)",
        "a\0b",
    ] {
        assert!(keys(&mut lib, bad).is_err(), "{bad}");
    }
    Ok(())
}
#[test]
fn combine_author_affiliation_mesh_year_range_and_main_pdf() -> TestResult {
    use reference_domain::MetadataField;
    use reference_storage::{AttachmentMode, AttachmentRole};
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("db");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let mut work = fixtures()?[0].bibliography();
    work.metadata = vec![
        MetadataField {
            name: "affiliation".into(),
            value: "Test University".into(),
            author: Some(0),
        },
        MetadataField {
            name: "mesh".into(),
            value: "Mice".into(),
            author: None,
        },
        MetadataField {
            name: "mesh".into(),
            value: "Dopamine/metabolism".into(),
            author: None,
        },
    ];
    let id = lib.register("alpha", &work)?;
    lib.register("beta", &work)?;
    let file = tmp.path().join("main.pdf");
    std::fs::write(&file, b"%PDF-1.7\n")?;
    SqliteStore::open(&db)?.attach(id, &file, AttachmentRole::Main, AttachmentMode::Managed)?;
    assert_eq!(
        keys(
            &mut lib,
            r#"affiliation:"test university" AND year:2020..2024 AND mesh:dopamine AND pdf:main"#
        )?,
        ["alpha"]
    );
    assert_eq!(keys(&mut lib, "pdf:no")?, ["beta"]);
    assert_eq!(keys(&mut lib, "pdf:yes")?, ["alpha"]);
    assert!(keys(&mut lib, "pdf:unknown").is_err());
    Ok(())
}

#[test]
fn identifier_search_matches_print_and_electronic_issn_but_never_a_partial_number() -> TestResult {
    use reference_domain::MetadataField;
    let tmp = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(tmp.path().join("library"))?);
    let mut w = fixtures()?[0].bibliography();
    w.metadata = vec![
        MetadataField {
            name: "issn".into(),
            value: "1234-567X (Electronic)".into(),
            author: None,
        },
        MetadataField {
            name: "issn".into(),
            value: "1212-3434 (Linking)".into(),
            author: None,
        },
        MetadataField {
            name: "orcid".into(),
            value: "https://orcid.org/0000-0001-2345-678X".into(),
            author: Some(0),
        },
        MetadataField {
            name: "isbn".into(),
            value: "978-1-23456-789-0".into(),
            author: None,
        },
    ];
    lib.register("alpha", &w)?;
    for term in [
        "issn:1234-567x",
        "issn:12123434",
        "issn:\"1212-3434 (Linking)\"",
        "isbn:9781234567890",
        "orcid:0000-0001-2345-678x",
    ] {
        assert_eq!(keys(&mut lib, term)?, ["alpha"], "{term}");
    }
    for term in ["issn:1234", "isbn:978", "orcid:678x", "issn:121234345"] {
        assert!(keys(&mut lib, term)?.is_empty(), "{term}");
    }
    Ok(())
}
