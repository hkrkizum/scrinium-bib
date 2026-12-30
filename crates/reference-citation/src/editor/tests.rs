use super::personal_apa_body;
use crate::{
    catalog::Catalog,
    layout::{self, Layouts, Slot},
};

#[test]
fn apa_suffixes_require_a_verified_personal_template() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path())?;
    let apa = catalog.draft("http://www.zotero.org/styles/apa", "Local APA")?;
    assert!(personal_apa_body(&apa.xml).is_some());
    let foreign = apa.xml.replace(&apa.info.id, "urn:foreign:style");
    assert!(personal_apa_body(&foreign).is_none());
    let unrelated = catalog.draft("http://www.zotero.org/styles/nature", "Local numeric")?;
    assert!(personal_apa_body(&unrelated.xml).is_none());
    let altered = apa.xml.replace(
        r#"disambiguate-add-year-suffix="true""#,
        r#"disambiguate-add-year-suffix="false""#,
    );
    assert!(personal_apa_body(&altered).is_none());
    let layouts = Layouts::from([(
        "article-journal".into(),
        vec![Slot {
            field: "title".into(),
            ..Slot::default()
        }],
    )]);
    let custom = layout::apply(&apa.xml, &layouts)?;
    assert!(personal_apa_body(&custom).is_none());
    Ok(())
}
