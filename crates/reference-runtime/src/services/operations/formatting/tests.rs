use super::*;

#[test]
fn an_unavailable_comparison_preserves_the_primary_preview()
-> std::result::Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path())?;
    let id = "http://www.zotero.org/styles/apa";
    let example = model::samples(Some(0))?.pop().ok_or("sample")?;
    let request = Request {
        catalog,
        plan: None,
        review: 0,
        editing: false,
        id: id.into(),
        pinned: Some("urn:unknown:other".into()),
        locale: "en-US".into(),
        works: vec![],
        pages: vec![],
        sites: Sites::new(),
        revision: Some("outdated".into()),
    };
    let rendered = request.run(Some(example))?;
    assert!(!rendered.primary.bibliography.is_empty());
    assert!(rendered.changed);
    assert!(matches!(rendered.other, Some(Err(_))));
    Ok(())
}
