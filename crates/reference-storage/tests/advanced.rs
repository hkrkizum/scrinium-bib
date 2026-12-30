mod support;

use reference_application::{Library, SearchFilter, SearchRequest, SearchSort};
use reference_domain::LabelKind;
use reference_storage::SqliteStore;
use reference_storage::advanced::{Condition, FlatQuery, inspect};
use support::{TestResult, fixtures};

fn literal(field: &str, value: &str) -> Condition {
    Condition {
        field: field.into(),
        value: value.into(),
        ..Default::default()
    }
}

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
                literal("any", "PHQ-9"),
                literal("title", r#"a, b: "OR" (c)\data"#),
                literal("doi", ""),
                literal("abc-23", "a:b"),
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
fn negation_and_regex_round_trip_without_reinterpreting_literal_values() -> TestResult {
    let text = r#"NOT title:/(?i)A\/B\s+(C|D) "x" \\$/ OR NOT doi:"" OR any:"NOT" OR author:"/x/""#;
    let flat = inspect(text)?.ok_or("flat expression required")?;
    assert_eq!(
        flat.terms,
        [
            Condition {
                negated: true,
                regex: true,
                ..literal("title", r#"(?i)A/B\s+(C|D) "x" \\$"#)
            },
            Condition {
                negated: true,
                ..literal("doi", "")
            },
            literal("any", "NOT"),
            literal("author", "/x/"),
        ]
    );
    assert_eq!(flat.to_string(), text);
    for text in [
        r#""title:/a/""#,
        r"NOT tag:/ /",
        r"title:/\\/",
        r"author:/\\\/end/",
        r#""AND":"NOT""#,
    ] {
        let flat = inspect(text)?.ok_or("flat expression required")?;
        assert_eq!(inspect(&flat.to_string())?, Some(flat));
    }
    assert_eq!(inspect("NOT (title:/x/ OR author:y)")?, None);
    Ok(())
}

#[test]
fn a_dangling_regex_escape_cannot_consume_the_next_condition() {
    let query = FlatQuery {
        any: false,
        terms: vec![
            Condition {
                regex: true,
                ..literal("title", r"abc\")
            },
            Condition {
                regex: true,
                ..literal("tag", " OR author:z")
            },
        ],
    };
    assert!(inspect(&query.to_string()).is_err());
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
fn an_indexed_scope_does_not_change_grouping_negation_or_unknown_years() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let mut library = Library::new(SqliteStore::open(tmp.path().join("scope"))?);
    let mut work = fixtures()?[0].bibliography();
    for (key, year, title) in [
        ("f", None, "First"),
        ("s", Some(2024), "Second"),
        ("t", Some(2024), "Third"),
        ("x", Some(2025), "Fourth"),
    ] {
        work.year = year;
        work.title = title.into();
        library.register(key, &work)?;
    }
    for query in [
        "year:2024 AND (title:FI OR title:se)",
        "(title:se OR title:fo) AND year:2023..2024",
        "year:2024 AND NOT (title:th OR title:fo)",
        "key:s AND (year:2024 OR title:fi)",
    ] {
        assert_eq!(keys(&mut library, query)?, ["s"], "{query}");
    }
    assert_eq!(
        keys(
            &mut library,
            "year:2024 AND (title:fi OR title:se) OR title:fo"
        )?,
        ["s", "x"]
    );
    assert_eq!(
        keys(&mut library, "NOT (year:2024 AND (title:fi OR title:se))")?,
        ["f", "t", "x"]
    );
    assert_eq!(
        keys(&mut library, "NOT year:2024 AND (title:fi OR title:se)")?,
        ["f"]
    );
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
        terms: vec![literal(field, value), literal("year", "2020..2024")],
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
fn pdf_filter_intersects_scope_and_search_before_paging() -> TestResult {
    use reference_application::{ListScope, PdfFilter};
    use reference_storage::{AttachmentMode, AttachmentRole};
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let mut lib = Library::new(SqliteStore::open(&db)?);
    let mut store = SqliteStore::open(&db)?;
    let mut bib = fixtures()?[0].bibliography();
    bib.title = "B match".into();
    let linked = lib.register("linked", &bib)?;
    bib.title = "A match".into();
    let unresolved = lib.register("pending", &bib)?;
    let both = lib.register("both", &bib)?;
    bib.title = "C different".into();
    let none = lib.register("none", &bib)?;
    let pdf = dir.path().join("paper.pdf");
    std::fs::write(&pdf, b"%PDF-1.7\n")?;
    let link = store.attach(
        linked,
        &pdf,
        AttachmentRole::Other,
        AttachmentMode::External,
    )?;
    store.import_attachment(unresolved, dir.path(), "missing.pdf", AttachmentRole::Main)?;
    store.attach(
        both,
        &pdf,
        AttachmentRole::Supplement,
        AttachmentMode::Managed,
    )?;
    store.attach(both, &pdf, AttachmentRole::Main, AttachmentMode::External)?;
    let tag = lib.create_label(LabelKind::Tag, "Tagged")?;
    lib.set_membership(tag.id, &[linked, unresolved], true)?;
    let active = ListScope::Active(None);
    let tagged = ListScope::Active(Some(tag.id));
    let request = SearchRequest {
        filter: SearchFilter::TitleContains(""),
        sort: SearchSort::Title,
        generation: 1,
        offset: 0,
        limit: 1,
    };
    let mut ids = |scope, filter, pdf| {
        lib.filtered_list_index(SearchRequest { filter, ..request }, scope, pdf)
            .map(|index| index.ids)
    };
    let all = request.filter;
    assert_eq!(
        ids(active, all, PdfFilter::All)?,
        [unresolved, both, linked, none]
    );
    for (pdf, query, expected) in [
        (PdfFilter::With, "pdf:yes", [both, linked]),
        (PdfFilter::Without, "pdf:no", [unresolved, none]),
    ] {
        assert_eq!(ids(active, all, pdf)?, expected);
        assert_eq!(
            ids(active, SearchFilter::Advanced(query), PdfFilter::All)?,
            expected
        );
    }
    assert_eq!(ids(tagged, all, PdfFilter::With)?, [linked]);
    assert_eq!(
        ids(
            active,
            SearchFilter::TitleContains("match"),
            PdfFilter::Without
        )?,
        [unresolved]
    );
    assert_eq!(
        ids(
            tagged,
            SearchFilter::Advanced("key:both OR key:linked"),
            PdfFilter::With
        )?,
        [linked]
    );
    assert!(ids(active, SearchFilter::Advanced("pdf:no"), PdfFilter::With)?.is_empty());
    store.remove_attachment(&link)?;
    assert_eq!(ids(tagged, all, PdfFilter::Without)?, [unresolved, linked]);
    lib.move_to_trash(&[both, none])?;
    assert_eq!(
        lib.filtered_list_index(request, ListScope::Trash, PdfFilter::With)?
            .ids,
        [both]
    );
    assert_eq!(
        lib.filtered_list_index(request, ListScope::Trash, PdfFilter::Without)?
            .ids,
        [none]
    );
    assert!(
        lib.filtered_list_index(request, active, PdfFilter::With)?
            .ids
            .is_empty()
    );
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

#[test]
fn not_binds_before_and_then_or_and_includes_null_years() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(tmp.path().join("library"))?);
    for (n, item) in fixtures()?.iter().enumerate() {
        let mut work = item.bibliography();
        if n == 0 {
            work.year = None;
            work.authors.clear();
        }
        lib.register(&item.id, &work)?;
    }
    assert_eq!(
        keys(&mut lib, "NOT year:2024")?,
        ["study2024a", "group2025"]
    );
    assert_eq!(keys(&mut lib, r#"year:"" AND author:"""#)?, ["study2024a"]);
    assert_eq!(
        keys(&mut lib, r#"NOT year:"" AND NOT journal:"""#)?,
        ["study2024b"]
    );
    assert_eq!(
        keys(&mut lib, "not year:2024 AND kind:report OR title:PHQ")?,
        ["study2024b", "group2025"]
    );
    assert_eq!(
        keys(&mut lib, "NOT (year:2024 OR kind:report)")?,
        ["study2024a"]
    );
    assert_eq!(keys(&mut lib, "NOT NOT year:2024")?, ["study2024b"]);
    Ok(())
}

#[test]
fn empty_fields_include_whitespace_unless_any_value_has_content() -> TestResult {
    use reference_domain::{Author, MetadataField};
    let tmp = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(tmp.path().join("library"))?);
    let mut work = fixtures()?[0].bibliography();
    work.abstract_text = Some("\t\n".into());
    work.container_title = Some("\u{3000}".into());
    work.authors = vec![Author::Organization(" \t".into()); 2];
    work.metadata = vec![MetadataField {
        name: "keyword".into(),
        value: "\u{3000}\t\n".into(),
        author: None,
    }];
    lib.register("blank", &work)?;
    work.abstract_text = Some("\tA\n".into());
    work.container_title = Some(" Journal ".into());
    work.authors.push(Author::Organization("Lab".into()));
    work.metadata.push(MetadataField {
        name: "keyword".into(),
        value: "Mice".into(),
        author: None,
    });
    lib.register("present", &work)?;
    for field in ["abstract", "journal", "author", "keyword"] {
        let missing = format!(r#"{field}:"""#);
        assert_eq!(keys(&mut lib, &missing)?, ["blank"], "{field}");
        assert_eq!(
            keys(&mut lib, &format!("NOT {missing}"))?,
            ["present"],
            "{field}"
        );
    }
    Ok(())
}

#[test]
fn regex_uses_original_fields_and_never_joins_values_across_rows() -> TestResult {
    use reference_domain::{Author, MetadataField};
    let tmp = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(tmp.path().join("library"))?);
    let mut work = fixtures()?[0].bibliography();
    work.title = r"Alpha/Beta 12 \Test".into();
    work.container_title = Some("Test Journal".into());
    work.doi = Some("https://doi.org/10.1234/Ab".into());
    work.pmid = Some("00123".into());
    work.abstract_text = Some("first\nSECOND".into());
    work.authors = vec![
        Author::Person {
            family: "Smith".into(),
            given: "Zo\u{eb}".into(),
        },
        Author::Organization("US Lab".into()),
    ];
    for value in ["Mice", "Study A"] {
        work.metadata.push(MetadataField {
            name: "mesh".into(),
            value: value.into(),
            author: None,
        });
    }
    let id = lib.register("TestKey", &work)?;
    for (kind, name) in [
        (LabelKind::Tag, "A/B"),
        (LabelKind::Collection, "Group One"),
    ] {
        let label = lib.create_label(kind, name)?;
        lib.set_membership(label.id, &[id], true)?;
    }
    let mut other = fixtures()?[2].bibliography();
    other.title = "/Alpha/".into();
    lib.register("other", &other)?;
    for term in [
        r"title:/^Alpha\/Beta \d+ \\Test$/",
        r"title:/(?i)^alpha/",
        r"journal:/^Test (Journal|Magazine)$/",
        r"author:/^Smith Zo.$/",
        r"author:/^US Lab$/",
        r"year:/^20(23|24)$/",
        r"kind:/^article-/",
        r"key:/^TestK/",
        r"abstract:/(?m)^SECOND$/",
        r"pmid:/^00\d{3}$/",
        r"doi:/^https:\/\/doi\.org\/.*\/Ab$/",
        r"mesh:/^(Study A|other)$/",
        r"tag:/^A\/B$/",
        r"collection:/^Group One$/",
        r"any:/^Mice$/",
        r"any:/^US Lab$/",
        r#"NOT mesh:"" AND NOT tag:"" AND NOT collection:"""#,
        r"title:/Alpha/ AND NOT (tag:/missing/ OR year:/2025/)",
    ] {
        assert_eq!(keys(&mut lib, term)?, ["TestKey"], "{term}");
    }
    for term in [
        r"title:/^alpha/",
        r"mesh:/mice/",
        r"author:/(?s)Smith.*Lab/",
        r"mesh:/(?s)Mice.*Study/",
        r#"title:/x' OR 1=1 --/"#,
    ] {
        assert!(keys(&mut lib, term)?.is_empty(), "{term}");
    }
    for term in [
        r#"title:"/Alpha/""#,
        r#"tag:"" AND mesh:"""#,
        r"NOT doi:/.*/",
        r"NOT abstract:/SECOND/",
    ] {
        assert_eq!(keys(&mut lib, term)?, ["other"], "{term}");
    }
    Ok(())
}

#[test]
fn scoped_regex_queries_refresh_both_the_ordered_ids_and_page_count() -> TestResult {
    use reference_application::ListScope;
    let tmp = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(tmp.path().join("library"))?);
    let mut ids = Vec::new();
    for item in fixtures()? {
        ids.push(lib.register(&item.id, &item.bibliography())?);
    }
    let tag = lib.create_label(LabelKind::Tag, "Selected")?;
    lib.set_membership(tag.id, &ids[1..], true)?;
    for (query, expected) in [
        ("author:/^\u{5c71}\u{7530}/", ids[1]),
        ("author:/\u{7814}\u{7a76}\u{73ed}$/", ids[2]),
    ] {
        let request = SearchRequest {
            filter: SearchFilter::Advanced(query),
            sort: SearchSort::Title,
            generation: 5,
            limit: 1,
            offset: 0,
        };
        let index = lib.list_index(request, ListScope::Active(Some(tag.id)))?;
        assert_eq!(index.ids, [expected]);
        let page = lib.browse(request, Some(tag.id))?.page;
        assert_eq!(page.total, 1);
        assert_eq!(page.records[0].id, expected);
    }
    Ok(())
}

#[test]
fn malformed_expressions_and_oversized_compiled_patterns_are_rejected() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let mut lib = Library::new(SqliteStore::open(tmp.path().join("library"))?);
    for bad in [
        "NOT",
        "a NOT b",
        "a OR NOT",
        "(NOT)",
        "NOT OR b",
        "title:/",
        "title://",
        "title:/unclosed",
        "title:/ok/i",
        "title:/ok/more",
        r"title:/x\/",
        "title:/[/",
        "title:/x{999999999}/",
        "pdf:/yes/",
    ] {
        assert!(inspect(bad).is_err(), "{bad}");
        assert!(keys(&mut lib, bad).is_err(), "{bad}");
    }
    Ok(())
}

#[test]
fn stored_nbib_fields_share_lookup_names_but_keep_original_keys_and_values() -> TestResult {
    use reference_import::{Format, parse};
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library");
    let source = b"PMID- 12345\nSTAT- MEDLINE\nTI  - Exercise\n";
    let mut records = parse(Format::Nbib, source)?;
    let original = records.remove(0).work;
    let mut lib = Library::new(SqliteStore::open(&db)?);
    lib.register("nbib", &original)?;
    lib.register("plain", &fixtures()?[0].bibliography())?;
    drop(lib);

    let mut lib = Library::new(SqliteStore::open_existing(&db)?);
    for query in [
        "title:Exercise",
        "STAT:MEDLINE",
        "sTaT:medline",
        "STAT:/^MEDLINE$/",
        r#"NOT STAT:"""#,
        "stat:med AND STAT:/LINE$/",
    ] {
        assert_eq!(keys(&mut lib, query)?, ["nbib"], "{query}");
        let saved = inspect(query)?.ok_or("flat query")?.to_string();
        assert_eq!(keys(&mut lib, &saved)?, ["nbib"], "{saved}");
    }
    assert_eq!(keys(&mut lib, r#"STAT:"""#)?, ["plain"]);
    assert_eq!(keys(&mut lib, "NOT stat:/MED/")?, ["plain"]);
    assert!(keys(&mut lib, "stat:/medline/")?.is_empty());
    let saved = lib.list()?.remove(0).bibliography;
    assert_eq!(saved, original);
    assert!(saved.metadata.iter().any(|f| f.name == "STAT"));

    // Ordinary SQLite edits use no application-defined functions. Reuse
    // the same reader to catch stale or case-sensitive field dictionaries.
    let other = rusqlite::Connection::open(&db)?;
    other.execute(
        "INSERT INTO work_metadata VALUES (2, 0, ?1, 'LOCAL', NULL)",
        [" \u{ff33}TaT\t"],
    )?;
    assert_eq!(keys(&mut lib, "STAT:LOCAL")?, ["plain"]);
    assert_eq!(keys(&mut lib, "stat:/^LOCAL$/")?, ["plain"]);
    assert!(keys(&mut lib, r#"stat:"""#)?.is_empty());
    other.execute("UPDATE work_metadata SET name='Other' WHERE work_id=2", [])?;
    assert_eq!(keys(&mut lib, r#"stat:"""#)?, ["plain"]);
    Ok(())
}
