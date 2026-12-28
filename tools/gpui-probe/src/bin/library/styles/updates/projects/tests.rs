use super::super::EXTERNAL;
use super::*;
use crate::styles::model::samples;
use reference_application::Library;

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn retry_recovers_confirmed_output_after_the_final_catalog_rename_fails() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("refs.json");
    let mut after = store.create("Paper", &path, Format::CslJson)?;
    let catalog = store.catalog_path()?;
    let old = dir.path().join("original");
    let works = SqliteStore::read_selection(&store.registry.db, &[a])?;
    let export = quarto::prepare(&works)?;
    after.projects[0].ids.push(a);
    after.projects[0].keys = keys(&works);
    after.projects[0].digest = digest(export.content().as_bytes());
    let result = store.commit(&catalog, &after, || {
        fs::write(&path, export.content()).map_err(|_| WRITE)?;
        fs::rename(&catalog, &old).map_err(|_| WRITE)?;
        fs::create_dir(&catalog).map_err(|_| WRITE)?;
        Ok(())
    });
    assert_eq!(result, Err(LOCAL));
    fs::remove_dir(&catalog)?;
    fs::rename(&old, &catalog)?;
    let reopened = Store::at(dir.path(), &store.registry.db)?;
    assert_eq!(reopened.load()?, after);
    assert_eq!(reopened.publish("Paper", &[a, b])?.added, 1);
    Ok(())
}

#[test]
fn tracked_exports_and_writing_projects_must_not_share_a_destination() -> Test {
    use super::super::{Link, Source};
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("refs.json");
    store.create("Paper", &path, Format::CslJson)?;
    store.publish("Paper", &[a])?;
    let registry = &store.registry;
    let works = SqliteStore::read_selection(&registry.db, &[a])?;
    let export = quarto::prepare(&works)?;
    fs::remove_file(&path)?;
    export.save(&path)?;
    let source = Source::Fixed(vec![a.0]);
    assert!(
        registry
            .track(&path, source.clone(), &works, &export)
            .is_err()
    );
    registry.edit(|links| {
        links.push(Link {
            instance: SqliteStore::export_identity(&registry.db).map_err(|_| LIBRARY)?,
            path: path.canonicalize().map_err(|_| LOCAL)?,
            source,
            format: export.format(),
            digest: digest(export.content().as_bytes()),
            keys: keys(&works),
        });
        Ok(())
    })?;
    assert!(store.publish("Paper", &[b]).is_err());
    assert_eq!(fs::read_to_string(&path)?, export.content());
    Ok(())
}

fn fixture(root: &Path) -> Result<(Store, ReferenceId, ReferenceId), Box<dyn std::error::Error>> {
    let db = root.join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let work = &samples(None)?[0].bibliography;
    let a = library.register("alpha", work)?;
    let b = library.register("\u{5c71}\u{7530}2024", work)?;
    Ok((Store::at(root, &db)?, a, b))
}

#[test]
fn opening_is_read_only_and_new_projects_activate_without_touching_library_settings() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    assert_eq!(store.load()?, Catalog::default());
    assert!(!store.registry.projects.exists());
    let db = &store.registry.db;
    assert!(SqliteStore::export_identity(db).is_err());
    let path = dir.path().join("references.json");
    let created = store.create("  Review  ", &path, Format::CslJson)?;
    assert_eq!(created.active.as_deref(), Some("Review"));
    assert_eq!(
        created.active().ok_or("missing active")?.path,
        path.canonicalize()?
    );
    assert_eq!(fs::read_to_string(&path)?, "[]\n");
    let published = store.publish("Review", &[b, a, b])?;
    assert_eq!(published.added, 2);
    assert_eq!(published.text, "[@q266d8055c0b1dd795; @alpha]");
    let reopened = Store::at(dir.path(), db)?;
    let catalog = reopened.load()?;
    assert_eq!(catalog, published.catalog);
    let active = catalog.active().ok_or("project not restored")?;
    assert_eq!(active.ids, [b, a]);
    assert_eq!(active.keys, ["q266d8055c0b1dd795", "alpha"]);
    let output = fs::read(&path)?;
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&output)?;
    assert_eq!(rows.len(), 2);
    for (row, key) in rows.iter().zip(&active.keys) {
        assert_eq!(row["id"], *key);
    }
    let repeated = reopened.publish("Review", &[a, b])?;
    assert_eq!(repeated.text, "[@alpha; @q266d8055c0b1dd795]");
    assert_eq!(repeated.added, 0);
    assert_eq!(fs::read(&path)?, output);
    assert!(!config::library_path(db).exists());
    assert!(store.registry.list()?.is_empty());
    Ok(())
}

#[test]
fn switching_preserves_each_membership_and_rejects_an_old_copy_request() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let file = dir.path().join("first.json");
    store.create("First", &file, Format::CslJson)?;
    store.publish("First", &[a])?;
    let next = dir.path().join("next.bib");
    store.create("Second", &next, Format::BibTex)?;
    assert!(store.publish("First", &[b]).is_err());
    assert!(!fs::read_to_string(&file)?.contains("q266d"));
    assert!(fs::read_to_string(&next)?.is_empty());
    assert_eq!(store.publish("Second", &[b])?.added, 1);
    assert!(fs::read_to_string(&next)?.contains("q266d8055c0b1dd795"));
    assert!(store.select(Some("Unknown")).is_err());
    let current = store.select(Some("First"))?;
    assert_eq!(current.active().ok_or("missing first")?.ids, [a]);
    assert_eq!(store.publish("First", &[a, b])?.added, 1);
    assert!(store.select(None)?.active().is_none());
    assert!(store.load()?.active().is_none());
    assert!(store.publish("First", &[a]).is_err());
    assert_eq!(store.load()?.projects.len(), 2);
    Ok(())
}

#[test]
fn creation_requires_a_unique_name_and_fresh_absolute_matching_path() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, _, _) = fixture(dir.path())?;
    let file = dir.path().join("existing.json");
    let unused = dir.path().join("unused.json");
    fs::write(&file, b"manual")?;
    assert_eq!(
        store.create("Review", &file, Format::CslJson),
        Err("quarto-exists")
    );
    assert_eq!(fs::read(&file)?, b"manual");
    assert_eq!(store.load()?, Catalog::default());
    assert_eq!(store.select(None)?, Catalog::default());
    assert!(SqliteStore::export_identity(&store.registry.db).is_err());
    assert!(
        store
            .create("Review", Path::new("refs.json"), Format::CslJson)
            .is_err()
    );
    assert!(store.create("Review", &unused, Format::BibTex).is_err());
    assert!(store.create(" ", &unused, Format::CslJson).is_err());
    assert!(store.create("Bad\nName", &unused, Format::CslJson).is_err());
    assert!(
        store
            .create(&"a".repeat(101), &unused, Format::CslJson)
            .is_err()
    );
    let bib = dir.path().join("first.bib");
    let first = store.create("Review", &bib, Format::BibLaTex)?;
    assert!(store.create(" review ", &unused, Format::CslJson).is_err());
    assert!(!unused.exists());
    fs::remove_file(&bib)?;
    assert!(store.create("Other", &bib, Format::BibLaTex).is_err());
    assert_eq!(store.load()?, first);
    Ok(())
}

#[test]
fn corrupt_state_and_a_busy_writer_never_mutate_the_bibliography() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let file = dir.path().join("refs.bib");
    store.create("Paper", &file, Format::BibLaTex)?;
    assert_eq!(store.publish("Paper", &[b])?.text, "[@q266d8055c0b1dd795]");
    assert!(fs::read_to_string(&file)?.contains("q266d8055c0b1dd795"));
    let bytes = fs::read(&file)?;
    let lock = store.lock()?;
    assert_eq!(store.publish("Paper", &[a]).err(), Some(LOCAL));
    drop(lock);
    let mut catalog = store.load()?;
    catalog.projects[0].keys[0] = "oldalias".into();
    fs::write(store.catalog_path()?, serde_json::to_vec(&catalog)?)?;
    assert_eq!(store.publish("Paper", &[a]).err(), Some(KEY));
    catalog.projects[0].keys.clear();
    fs::write(store.catalog_path()?, serde_json::to_vec(&catalog)?)?;
    assert_eq!(store.publish("Paper", &[a]).err(), Some(LOCAL));
    assert_eq!(fs::read(&file)?, bytes);
    Ok(())
}

#[test]
fn aliases_that_collide_and_missing_references_block_the_whole_copy() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let mut library = Library::new(SqliteStore::open_existing(&store.registry.db)?);
    let clash = library.register("q266d8055c0b1dd795", &samples(None)?[0].bibliography)?;
    let file = dir.path().join("refs.json");
    store.create("Paper", &file, Format::CslJson)?;
    let original = store.publish("Paper", &[b])?.catalog;
    let bytes = fs::read(&file)?;
    for ids in [vec![a, clash], vec![a, ReferenceId(777)], vec![]] {
        assert!(store.publish("Paper", &ids).is_err());
        assert_eq!(store.load()?, original);
        assert_eq!(fs::read(&file)?, bytes);
    }
    Ok(())
}

#[test]
fn external_edits_and_missing_files_stop_even_duplicate_copies() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let file = dir.path().join("refs.json");
    store.create("Paper", &file, Format::CslJson)?;
    let original = store.publish("Paper", &[a])?.catalog;
    fs::write(&file, b"external")?;
    for id in [a, b] {
        assert_eq!(store.publish("Paper", &[id]).err(), Some(EXTERNAL));
        assert_eq!(fs::read(&file)?, b"external");
        assert_eq!(store.load()?, original);
    }
    fs::remove_file(&file)?;
    assert!(store.publish("Paper", &[a]).is_err());
    assert!(!file.exists());
    Ok(())
}

#[test]
fn a_replaced_database_cannot_publish_using_previous_local_authority() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let file = dir.path().join("refs.json");
    store.create("Paper", &file, Format::CslJson)?;
    let db = &store.registry.db;
    fs::rename(db, dir.path().join("old.sqlite3"))?;
    let (other, first, _) = fixture(dir.path())?;
    assert_eq!(a, first);
    // Opening a restored library at a known location must still allow
    // ordinary copy-only use, without enabling any local output links.
    assert_eq!(other.load()?, Catalog::default());
    assert_eq!(other.select(None)?, Catalog::default());
    assert!(SqliteStore::export_identity(&other.registry.db).is_err());
    assert!(other.publish("Paper", &[first]).is_err());
    assert!(store.publish("Paper", &[a]).is_err());
    assert_eq!(fs::read(&file)?, b"[]\n");
    Ok(())
}
