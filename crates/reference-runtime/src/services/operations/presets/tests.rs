use super::Edit::*;
use super::*;

type Result = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
fn edits_preserve_other_settings_and_cannot_replace_a_changed_definition() -> Result {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("source.sqlite3");
    let other = dir.path().join("other.sqlite3");
    let mut current = SEARCHES.load(&db)?;
    current.edit(New("One", "year:2010".into()))?;
    let mut stale = SEARCHES.load(&db)?;
    config::update_library(&db, |settings| {
        settings.copy_format = "at".into();
        Ok(())
    })?;
    current.edit(Update("One", "year:2024".into()))?;
    assert_eq!(stale.edit(Delete("One")), Err("preset-stale"));
    assert_eq!(stale.entries()["One"], "year:2010");
    current.edit(Rename("One", "Two"))?;
    let reloaded = config::library(&db)?;
    assert_eq!(reloaded.searches["Two"], "year:2024");
    assert_eq!(reloaded.copy_format, "at");
    assert!(SEARCHES.load(&other)?.entries().is_empty());
    current.edit(Delete("Two"))?;
    assert!(SEARCHES.load(&db)?.entries().is_empty());
    Ok(())
}

#[test]
fn rename_and_update_preserve_identity_but_delete_and_recreate_invalidate_the_selection() -> Result
{
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("source.sqlite3");
    let mut current = SEARCHES.load(&db)?;
    current.edit(New("A", "year:2022".into()))?;
    let original = current.identities["A"].clone();
    current.edit(Rename("A", "B"))?;
    current.edit(Update("B", "year:2021".into()))?;
    assert_eq!(current.identities["B"], original);
    let mut stale = SEARCHES.load(&db)?;
    current.edit(Delete("B"))?;
    assert!(current.identities.is_empty());
    current.edit(New("B", "year:2021".into()))?;
    assert_ne!(current.identities["B"], original);
    assert_eq!(stale.edit(Delete("B")), Err("preset-stale"));
    assert_eq!(config::library(&db)?.search_ids, current.identities);
    Ok(())
}

#[test]
fn reopening_merges_columns_with_latest_panes_and_rejects_a_recreated_view() -> Result {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("source.sqlite3");
    let mut current = VIEWS.load(&db)?;
    let mut view = config::test_view();
    view.columns.reverse();
    current.edit(New("All", view.clone()))?;
    let stale = VIEWS.load(&db)?;
    current.edit(Delete("All"))?;
    current.edit(New("All", view.clone()))?;
    assert!(matches!(
        stale.open("All", &[], SavedList::default()),
        Err("preset-stale")
    ));
    assert!(config::library(&db)?.list.is_none());
    config::update_library(&db, |settings| {
        settings.list = Some(SavedList {
            right: 460,
            tag_order: vec![42, 41],
            ..SavedList::default()
        });
        Ok(())
    })?;
    let (query, saved) = current.open("All", &[], SavedList::default())?;
    assert_eq!(query.term, view.filters.term);
    assert_eq!(saved.right, 460);
    assert_eq!(saved.tag_order, [42, 41]);
    assert_eq!(saved.columns, view.columns);
    assert_eq!(config::library(&db)?.list, Some(saved));
    Ok(())
}

#[test]
fn profiles_are_isolated_from_named_queries_and_invalid_inputs_cannot_replace_either() -> Result {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("source.sqlite3");
    let mut profiles = PROFILES.load(&db)?;
    profiles.edit(New("A", profile(Format::Ris, "study", "")?))?;
    let mut searches = SEARCHES.load(&db)?;
    searches.edit(New("A", "year:2025".into()))?;
    assert_eq!(
        searches.edit(Update("A", "title:/[/".into())),
        Err("saved-search-error")
    );
    assert_eq!(searches.entries()["A"], "year:2025");
    assert_eq!(PROFILES.load(&db)?.entries()["A"].source, "study");
    Ok(())
}
