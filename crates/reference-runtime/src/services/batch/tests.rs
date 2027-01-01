use super::*;
use crate::policy::test_view;

#[test]
fn replacing_a_saved_view_under_the_same_name_never_retargets_a_batch()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let original = Origin::NamedView {
        name: "Draft".into(),
        id: "1".repeat(32),
    };
    config::update_library(&db, |cfg| {
        cfg.view_ids.insert("Draft".into(), "2".repeat(32));
        cfg.views.insert("Draft".into(), test_view());
        Ok(())
    })?;
    assert_eq!(live_ids(&db, &original), Err("batch-changed"));
    assert!(!db.exists());
    Ok(())
}
