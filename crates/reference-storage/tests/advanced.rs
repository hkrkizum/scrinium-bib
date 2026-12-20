mod support;

use reference_application::{Library, SearchFilter, SearchRequest, SearchSort};
use reference_domain::LabelKind;
use reference_storage::SqliteStore;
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
