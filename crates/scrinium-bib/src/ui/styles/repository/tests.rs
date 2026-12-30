use super::*;
use reference_citation::public::Repository;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
const LOCAL: &str = "http://www.zotero.org/styles/fict";
const CHILD: &str = "http://www.zotero.org/styles/fictional-journal";
const BUILTIN: &str = "http://www.zotero.org/styles/apa";

fn repository() -> TestResult<Repository> {
    Ok(Repository::parse(br#"[
        {"title":"New Name","name":"fict","dependent":0,"categories":{"format":"numeric","fields":["medicine"]},"updated":"2025-01-01 00:00:00","href":"https://www.zotero.org/styles/fict"},
        {"title":"Fictional Journal","name":"fictional-journal","dependent":1,"categories":{"format":"numeric","fields":["medicine"]},"updated":"2025-01-01 00:00:00","href":"https://www.zotero.org/styles/fictional-journal"},
        {"title":"APA","name":"apa","dependent":0,"categories":{"format":"author-date","fields":["psychology"]},"updated":"2099-01-01 00:00:00","href":"https://www.zotero.org/styles/apa"}
    ]"#)?)
}

fn data(dir: &std::path::Path) -> TestResult<List> {
    let mut catalog = Catalog::open(dir)?;
    let plan=catalog.stage_xml(&[format!(r#"<style xmlns="http://purl.org/net/xbiblio/csl" version="1.0" class="in-text">
        <info><title>Old Name</title><id>{LOCAL}</id><issn>0000-0123</issn><updated>2024-01-01T00:00:00Z</updated></info>
        <citation><layout><text variable="citation-number"/></layout></citation>
        <bibliography><layout><text variable="title"/></layout></bibliography></style>"#)])?;
    catalog.apply(plan, false)?;
    Ok(List::new(catalog))
}

#[test]
fn offline_only_installed_styles_are_searchable_and_cannot_request_a_download() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut list = data(dir.path())?;
    assert_eq!(list.search("00000123", Scope::All), [LOCAL]);
    assert_eq!(list.kind(LOCAL), Kind::Local);
    assert!(!list.toggle(LOCAL));
    assert!(list.picks.is_empty());
    Ok(())
}

#[test]
fn merge_by_id_preserves_both_names_and_only_offers_real_update_candidates() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut list = data(dir.path())?;
    let installed = list.catalog.styles().len();
    list.replace(repository()?);
    assert_eq!(list.search("", Scope::All).len(), installed + 1);
    assert_eq!(list.search("", Scope::Installed).len(), installed);
    assert_eq!(list.search("", Scope::Updates), [LOCAL]);
    assert_eq!(list.search("old name", Scope::All), [LOCAL]);
    assert_eq!(list.search("new NAME", Scope::Installed), [LOCAL]);
    assert_eq!(list.kind(BUILTIN), Kind::Builtin);
    assert_eq!(list.kind(LOCAL), Kind::Update);
    assert_eq!(list.kind(CHILD), Kind::Available);
    assert!(!list.toggle(BUILTIN));
    Ok(())
}

#[test]
fn batch_selection_survives_query_changes_and_drops_ids_missing_from_updated_index() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut list = data(dir.path())?;
    list.replace(repository()?);
    assert!(list.toggle(CHILD));
    assert!(list.toggle(LOCAL));
    assert_eq!(list.search("JOURNAL medicine", Scope::Selected), [CHILD]);
    assert_eq!(list.search("", Scope::Selected), [LOCAL, CHILD]);
    assert!(list.toggle(LOCAL));
    assert_eq!(list.search("", Scope::Selected), [CHILD]);
    let removed=list.replace(Repository::parse(br#"[{"title":"New Name","name":"fict","dependent":0,"categories":{"format":"numeric","fields":["medicine"]},"updated":"2025-01-01 00:00:00","href":"https://www.zotero.org/styles/fict"}]"#)?);
    assert_eq!(removed, 1);
    assert!(list.picks.is_empty());
    assert!(!list.toggle(CHILD));
    Ok(())
}

#[test]
fn query_can_mix_local_issn_and_the_public_name_or_subject() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut list = data(dir.path())?;
    list.replace(repository()?);
    assert_eq!(list.search("0000-0123 medicine", Scope::Updates), [LOCAL]);
    assert_eq!(list.search("new 00000123", Scope::Installed), [LOCAL]);
    assert!(list.search("0000-0123 agriculture", Scope::All).is_empty());
    Ok(())
}
