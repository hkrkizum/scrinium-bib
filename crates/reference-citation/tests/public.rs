//! No network: exercise the real callback boundary with synthetic feed rows.

use std::cell::RefCell;

use reference_citation::{
    catalog::Catalog,
    public::{INDEX_URL, MAX_INDEX_BYTES, MAX_STYLE_BYTES, Repository},
};
use serde_json::{Value, json};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
const PARENT: &str = "http://www.zotero.org/styles/fict-parent";
const CHILD: &str = "http://www.zotero.org/styles/fict-journal";
const PARENT_URL: &str = "https://www.zotero.org/styles/fict-parent";
const CHILD_URL: &str = "https://www.zotero.org/styles/fict-journal";

fn row(name: &str, dependent: u8) -> Value {
    json!({
        "name":name, "dependent":dependent,
        "title": if dependent==0 { "Fictional Archive" } else { "Journal of Imaginary Astronomy" },
        "titleShort": if dependent==0 { "FA" } else { "JIA" },
        "categories":{"format":"numeric","fields":["astronomy","science"]},
        "updated":"2025-01-01 00:00:00",
        "href":format!("https://www.zotero.org/styles/{name}"),
    })
}

fn repository() -> TestResult<Repository> {
    let json = json!([row("fict-journal", 1), row("fict-parent", 0)]);
    Ok(Repository::parse(&serde_json::to_vec(&json)?)?)
}

fn parent(timestamp: &str) -> String {
    format!(
        r#"<style xmlns="http://purl.org/net/xbiblio/csl" version="1.0" class="in-text">
    <info><title>Fictional Archive</title><id>{PARENT}</id><updated>{timestamp}</updated></info>
    <citation><layout><text variable="citation-number"/></layout></citation>
    <bibliography><layout><text variable="title"/></layout></bibliography></style>"#
    )
}

fn child(parent: &str) -> String {
    format!(
        r#"<style xmlns="http://purl.org/net/xbiblio/csl" version="1.0">
    <info><title>Journal of Imaginary Astronomy</title><id>{CHILD}</id>
    <link href="{parent}" rel="independent-parent"/></info></style>"#
    )
}

#[test]
fn searches_names_abbreviations_categories_and_compares_same_style_in_utc() -> TestResult {
    assert_eq!(INDEX_URL, "https://www.zotero.org/styles-files/styles.json");
    let remote = repository()?;
    assert_eq!(remote.entries().len(), 2);
    assert_eq!(remote.search("astronomy NUMERIC").len(), 2);
    assert_eq!(remote.search("jia").first().ok_or("alias")?.id, CHILD);
    assert!(remote.get(CHILD).ok_or("child")?.matches("imaginary"));
    let source = remote.get(PARENT).ok_or("parent")?;
    assert!(!source.dependent);
    assert_eq!(source.short.as_deref(), Some("FA"));
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path())?;
    let staged = catalog.stage_xml(&[parent("2025-01-01T08:59:59+09:00")])?;
    let mut local = staged.resolve(PARENT)?.info;
    assert!(source.newer_than(&local));
    assert!(!remote.get(CHILD).ok_or("child")?.newer_than(&local));
    local.updated = Some("2024-12-31T19:00:00-05:00".into());
    assert!(!source.newer_than(&local));
    local.updated = None;
    assert!(!source.newer_than(&local));
    Ok(())
}

#[test]
fn invalid_or_hostile_indexes_fail_before_a_fetch() -> TestResult {
    for name in [
        "../escape",
        "unsafe/slash",
        "bad?x",
        "%2F",
        "UPPER",
        "",
        "evil#ref",
        "bad\\path",
    ] {
        let feed = json!([row(name, 0)]);
        assert!(
            Repository::parse(&serde_json::to_vec(&feed)?).is_err(),
            "{name}"
        );
    }
    for (key, value) in [
        ("href", json!("https://fake.example/styles/a")),
        ("dependent", json!(2)),
        ("title", json!("")),
        ("updated", json!("2025-02-31 00:00:00")),
    ] {
        let mut bad = row("a", 0);
        bad[key] = value;
        assert!(
            Repository::parse(&serde_json::to_vec(&vec![bad])?).is_err(),
            "{key}"
        );
    }
    let repeated = json!([row("same", 1), row("same", 0)]);
    assert!(Repository::parse(&serde_json::to_vec(&repeated)?).is_err());
    assert!(Repository::parse(b"[]").is_err());
    assert!(Repository::parse(&vec![b' '; MAX_INDEX_BYTES + 1]).is_err());
    Ok(())
}

#[test]
fn fetches_only_selected_styles_and_one_missing_independent_parent() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut local = Catalog::open(dir.path())?;
    let remote = repository()?;
    let fetched = RefCell::new(Vec::<String>::new());
    let fetch = |url: &str| {
        fetched.borrow_mut().push(url.to_owned());
        Ok(if url == CHILD_URL {
            child(PARENT)
        } else {
            parent("2024-05-14T00:00:00Z")
        })
    };
    let plan = remote.stage(&local, &[CHILD.into(), CHILD.into()], fetch)?;
    assert_eq!(plan.changes.len(), 2);
    assert!(plan.resolve(CHILD)?.xml.contains("<citation>"));
    assert_eq!(fetched.take(), [CHILD_URL, PARENT_URL]);
    assert!(local.get(CHILD).is_none());
    local.apply(plan, false)?;
    let same = remote.stage(&local, &[CHILD.into()], fetch)?;
    assert_eq!(fetched.take(), [CHILD_URL]);
    assert!(same.changes.is_empty());
    let requested = remote.stage(&local, &[CHILD.into(), PARENT.into()], fetch)?;
    assert_eq!(fetched.take(), [CHILD_URL, PARENT_URL]);
    assert!(requested.changes.is_empty());
    Ok(())
}

#[test]
fn never_follows_untrusted_parent_links_or_stages_unrelated_xml() -> TestResult {
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path().join("empty"))?;
    let remote = repository()?;
    let mut calls = Vec::<String>::new();
    assert!(
        remote
            .stage(&catalog, &[CHILD.into(), "unknown".into()], |url| {
                calls.push(url.to_owned());
                Ok(child(PARENT))
            })
            .is_err()
    );
    assert!(calls.is_empty());
    for response in [
        child("file:///bad"),
        child(CHILD),
        child("http://www.zotero.org/styles/not-listed"),
        parent("2025-01-01T00:00:00Z"),
        "x".repeat(MAX_STYLE_BYTES + 1),
    ] {
        let result = remote.stage(&catalog, &[CHILD.into()], |url| {
            calls.push(url.to_owned());
            Ok(response.clone())
        });
        assert!(result.is_err());
        assert_eq!(calls, [CHILD_URL]);
        calls.clear();
    }
    assert!(
        remote
            .stage(&catalog, &[CHILD.into()], |_| Ok(child(PARENT)))
            .is_err()
    );
    assert!(!dir.path().join("empty").exists());
    Ok(())
}
