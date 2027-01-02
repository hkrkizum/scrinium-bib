mod lifecycle;
mod seed;
mod word;
use super::super::EXTERNAL;
use super::*;
use crate::config::changes::Batch;
use crate::services::samples::samples;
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
    let output = fs::read(&path)?;
    fs::remove_file(&path)?;
    let startup = Batch {
        all: true,
        ..Batch::default()
    };
    reopened.registry.refresh_projects(&startup)?;
    let suspended = reopened.published()?;
    assert!(suspended.waiting("Paper"));
    assert!(!catalog.with_extension("pending").exists());
    let project = suspended.active().ok_or("missing project")?;
    assert_eq!(
        reopened.configure(project, Setting::Auto(true)),
        Err("repair36-waiting")
    );
    fs::write(&path, output)?;
    reopened.registry.refresh_projects(&startup)?;
    assert_eq!(reopened.published()?, after);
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
            owners: Default::default(),
            waiting: None,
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

fn public_id(store: &Store, id: ReferenceId) -> Result<String, Box<dyn std::error::Error>> {
    let rows = SqliteStore::read_selection(&store.registry.db, &[id])?;
    Ok(rows[0].citation_key.public_id().ok_or(KEY)?.to_owned())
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
    let first = public_id(&store, a)?;
    let second = public_id(&store, b)?;
    assert_ne!(first, second);
    assert_eq!(published.text, format!("[@{second}; @{first}]"));
    let reopened = Store::at(dir.path(), db)?;
    let catalog = reopened.load()?;
    assert_eq!(catalog, published.catalog);
    let active = catalog.active().ok_or("project not restored")?;
    assert_eq!(active.ids, [b, a]);
    assert_eq!(active.keys, [second.as_str(), first.as_str()]);
    let output = fs::read(&path)?;
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&output)?;
    assert_eq!(rows.len(), 2);
    for (row, key) in rows.iter().zip(&active.keys) {
        assert_eq!(row["id"], *key);
    }
    let repeated = reopened.publish("Review", &[a, b])?;
    assert_eq!(repeated.text, format!("[@{first}; @{second}]"));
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
    let second = public_id(&store, b)?;
    assert!(!fs::read_to_string(&file)?.contains(&second));
    assert!(fs::read_to_string(&next)?.is_empty());
    assert_eq!(store.publish("Second", &[b])?.added, 1);
    assert!(fs::read_to_string(&next)?.contains(&second));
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
    let second = public_id(&store, b)?;
    assert_eq!(store.publish("Paper", &[b])?.text, format!("[@{second}]"));
    assert!(fs::read_to_string(&file)?.contains(&second));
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
fn local_aliases_no_longer_collide_and_missing_references_block_the_whole_copy() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let mut library = Library::new(SqliteStore::open_existing(&store.registry.db)?);
    let clash = library.register("q266d8055c0b1dd795", &samples(None)?[0].bibliography)?;
    let file = dir.path().join("refs.json");
    store.create("Paper", &file, Format::CslJson)?;
    let original = store.publish("Paper", &[b, clash])?.catalog;
    let keys = &original.projects[0].keys;
    assert_eq!(keys, &[public_id(&store, b)?, public_id(&store, clash)?]);
    assert_ne!(keys[0], keys[1]);
    let bytes = fs::read(&file)?;
    for ids in [vec![a, ReferenceId(777)], vec![]] {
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

#[test]
fn preview_must_not_follow_a_copy_of_the_library_and_catalog() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let file = dir.path().join("proof.json");
    let created = store.create("Paper", &file, Format::CslJson)?;
    let proof = store.configure(created.active().ok_or(LOCAL)?, Setting::Stage(Stage::Proof))?;
    let review = store.preview(proof.active().ok_or(LOCAL)?, Change::Add(vec![a]))?;
    let key = public_id(&store, a)?;
    assert_eq!(review.key_changes(), (vec![key.as_str()], vec![]));

    let copy = dir.path().join("copy.sqlite3");
    fs::copy(&store.registry.db, &copy)?;
    let other = Store::at(dir.path(), &copy)?;
    fs::create_dir_all(&other.registry.projects)?;
    fs::copy(store.catalog_path()?, other.catalog_path()?)?;
    assert_eq!(other.load()?, proof);
    assert_eq!(other.apply(&review), Err(CHANGED));
    assert_eq!(other.load()?, proof);
    assert_eq!(fs::read_to_string(&file)?, "[]\n");
    assert_eq!(store.apply(&review)?.projects[0].ids, [a]);
    Ok(())
}

#[test]
fn identical_file_replacement_does_not_inherit_a_preview() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let file = dir.path().join("proof.json");
    let created = store.create("Paper", &file, Format::CslJson)?;
    let before = created.active().ok_or(LOCAL)?;
    let review = store.preview(before, Change::Add(vec![a]))?;
    let db = &store.registry.db;
    let old = dir.path().join("moved.sqlite3");
    fs::rename(db, &old)?;
    fs::copy(&old, db)?;
    assert_eq!(store.load()?, created);
    assert_eq!(store.apply(&review), Err(CHANGED));
    assert_eq!(store.load()?, created);
    assert_eq!(fs::read_to_string(&file)?, "[]\n");
    Ok(())
}

#[test]
fn preview_checks_the_source_revision_when_public_bytes_are_unchanged() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let file = dir.path().join("proof.json");
    let created = store.create("Paper", &file, Format::CslJson)?;
    let before = created.active().ok_or(LOCAL)?;
    let review = store.preview(before, Change::Add(vec![a]))?;
    let db = &store.registry.db;
    let original = SqliteStore::read_selection(db, &[a])?.remove(0);
    let mut library = Library::new(SqliteStore::open_existing(db)?);
    library.edit_labeled(&original, &original.bibliography, "a different hint")?;
    assert_eq!(store.apply(&review), Err(CHANGED));
    assert_eq!(fs::read_to_string(&file)?, "[]\n");
    Ok(())
}

#[test]
fn registered_quarto_keys_exclude_unknown_removed_and_other_project_keys() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let db = &store.registry.db;
    let path = dir.path().join("first.json");
    fs::write(&path, r#"[{"type":"book","id":"Existing"}]"#)?;
    let format = Format::CslJson;
    let first = store.adopt("First", &path, format, &inspect(&path, format)?)?;
    let before = first.active().ok_or(LOCAL)?;
    before.verify_registered(db, "Existing")?;
    assert_eq!(before.verify_registered(db, "Ghost"), Err(KEY));
    store.configure(before, Setting::Labeled(true))?;
    let published = store.publish("First", &[a])?;
    let project = published.catalog.active().ok_or(LOCAL)?;
    let key = public_id(&store, a)?;
    project.verify_registered(db, &key)?;
    assert_eq!(
        project.citation_for(db, std::slice::from_ref(&key), None)?,
        format!("[@{{{key}--alpha}}]")
    );
    store.create("Second", &dir.path().join("second.json"), format)?;
    store.publish("Second", &[b])?;
    assert_eq!(
        project.verify_registered(db, &public_id(&store, b)?),
        Err(KEY)
    );
    let after = store.apply(&store.preview(project, Change::Remove(a))?)?;
    after.projects[0].verify_registered(db, "Existing")?;
    assert_eq!(after.projects[0].verify_registered(db, &key), Err(KEY));
    Ok(())
}

#[test]
fn reviewed_removal_is_scoped_and_revalidates_the_exact_output() -> Test {
    use super::manage::Change;
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("one.json");
    store.create("One", &path, Format::CslJson)?;
    let before = store.publish("One", &[a, b])?.catalog.projects.remove(0);
    store.create("Two", &dir.path().join("two.json"), Format::CslJson)?;
    let review = store.preview(&before, Change::Remove(b))?;
    assert_eq!(review.keys(), [public_id(&store, a)?]);
    assert_eq!(
        review.key_changes(),
        (vec![], vec![before.keys[1].as_str()])
    );
    assert!(fs::read_to_string(&path)?.contains(&public_id(&store, b)?));
    let mut library = Library::new(SqliteStore::open_existing(&store.registry.db)?);
    let old = SqliteStore::read_selection(&store.registry.db, &[a])?.remove(0);
    let mut edited = old.bibliography.clone();
    edited.title = "Corrected title".into();
    library.edit(&old, &edited)?;
    assert_eq!(store.apply(&review), Err(CHANGED));
    let after = store.apply(&store.preview(&before, Change::Remove(b))?)?;
    assert_eq!(after.active.as_deref(), Some("Two"));
    assert_eq!(after.projects[0].ids, [a]);
    assert!(fs::read_to_string(&path)?.contains("Corrected title"));
    store.apply(&store.preview(&after.projects[0], Change::Remove(a))?)?;
    assert_eq!(fs::read_to_string(&path)?, "[]\n");
    assert_eq!(
        SqliteStore::read_selection(&store.registry.db, &[a, b])?.len(),
        2
    );
    Ok(())
}

#[test]
fn edit_refreshes_opted_in_destinations_and_reports_conflicts_without_losing_other_jobs() -> Test {
    use super::manage::Setting;
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    for name in ["Manual", "Conflict", "Auto", "Other"] {
        store.create(
            name,
            &dir.path().join(format!("{name}.bib")),
            Format::BibTex,
        )?;
        if name == "Other" {
            continue;
        }
        let catalog = store.publish(name, &[a])?.catalog;
        if name != "Manual" {
            store.configure(catalog.active().ok_or(LOCAL)?, Setting::Auto(true))?;
        }
    }
    fs::write(dir.path().join("Conflict.bib"), "manual")?;
    let mut library = Library::new(SqliteStore::open_existing(&store.registry.db)?);
    let old = SqliteStore::read_selection(&store.registry.db, &[a])?.remove(0);
    let mut edited = old.bibliography.clone();
    edited.title = "Corrected title".into();
    library.edit(&old, &edited)?;
    let (catalog, pending) = store.after_edit(a)?;
    assert_eq!(pending, ["Manual", "Conflict"]);
    assert_eq!(catalog.active.as_deref(), Some("Other"));
    assert_eq!(
        fs::read_to_string(dir.path().join("Conflict.bib"))?,
        "manual"
    );
    assert!(!fs::read_to_string(dir.path().join("Manual.bib"))?.contains("Corrected"));
    assert!(fs::read_to_string(dir.path().join("Auto.bib"))?.contains("Corrected"));
    Ok(())
}

#[test]
fn stale_members_are_reported_together_without_changing_the_bibliography() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("one.json");
    store.create("One", &path, Format::CslJson)?;
    let before = store.publish("One", &[a, b])?.catalog.projects.remove(0);
    let db = &store.registry.db;
    let bytes = fs::read(&path)?;
    assert_eq!(before.stale_keys(db)?, Vec::<String>::new());
    let mut library = Library::new(SqliteStore::open_existing(db)?);
    library.move_to_trash(&[a, b])?;
    assert_eq!(before.stale_keys(db)?, before.keys);
    assert!(store.preview(&before, Change::Remove(a)).is_err());
    assert_eq!(fs::read(path)?, bytes);
    Ok(())
}

#[test]
fn batch_repairs_bind_old_keys_and_survive_copy_without_changing_library_keys() -> Test {
    for format in [Format::CslJson, Format::BibTex, Format::BibLaTex] {
        let dir = tempfile::tempdir()?;
        let (store, a, b) = fixture(dir.path())?;
        let path = dir.path().join(format!("refs.{}", format.extension()));
        let empty = store.create("Paper", &path, format)?.projects.remove(0);
        let legacy = store.preview(
            &empty,
            Change::Repair(Repairs {
                targets: [("alpha".into(), Some(a)), ("beta".into(), Some(b))].into(),
                ..Repairs::default()
            }),
        )?;
        let old = store.apply(&legacy)?.projects.remove(0);
        let db = &store.registry.db;
        let mut library = Library::new(SqliteStore::open_existing(db)?);
        library.move_to_trash(&[a, b])?;
        let c = library.register("survivor", &samples(None)?[0].bibliography)?;
        let d = library.register("other", &samples(None)?[0].bibliography)?;
        let patch = |to| {
            Change::Repair(Repairs {
                targets: [
                    (old.keys[0].clone(), Some(c)),
                    (old.keys[1].clone(), Some(to)),
                ]
                .into(),
                ..Repairs::default()
            })
        };
        assert!(store.preview(&old, patch(c)).is_err());
        let review = store.preview(&old, patch(d))?;
        assert!(review.changed());
        let after = store.apply(&review)?.projects.remove(0);
        assert!(after.stale_keys(db)?.is_empty());
        assert_eq!(after.ids, [c, d]);
        assert_eq!(store.publish("Paper", &[c])?.text, "[@alpha]");
        assert_eq!(
            SqliteStore::read_selection(db, &[c])?[0]
                .citation_key
                .as_str(),
            "survivor"
        );
        assert_eq!(
            quarto::existing::keys(format, &fs::read_to_string(&path)?)?,
            old.keys
        );
        assert!(store.apply(&review).is_err());
    }
    Ok(())
}

#[test]
fn repair_rechecks_sources_and_removes_multiple_orphans_in_one_commit() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("refs.json");
    let chapter = dir.path().join("index.qmd");
    fs::write(&chapter, "No references")?;
    store.create("Paper", &path, Format::CslJson)?;
    let old = store.publish("Paper", &[a, b])?.catalog.projects.remove(0);
    let bytes = fs::read(&path)?;
    Library::new(SqliteStore::open_existing(&store.registry.db)?).move_to_trash(&[a, b])?;
    let changes = Repairs {
        targets: old.keys.iter().cloned().map(|k| (k, None)).collect(),
        inputs: vec![(chapter.clone(), digest(b"No references"))],
    };
    let review = store.preview(&old, Change::Repair(changes))?;
    fs::write(&chapter, format!("[@{}]", old.keys[0]))?;
    assert!(store.apply(&review).is_err());
    assert_eq!(fs::read(&path)?, bytes);
    fs::write(&chapter, "No references")?;
    assert!(store.apply(&review)?.projects[0].ids.is_empty());
    Ok(())
}

#[test]
fn manuscript_repair_preserves_two_markers_for_one_record_and_rechecks_the_draft() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("paper.docx");
    fs::write(&path, b"saved")?;
    let empty = store.enroll("Paper", &path, ProjectFormat::Word, None, Syntax::Standard)?;
    let legacy = store.preview(
        empty.active().ok_or(LOCAL)?,
        Change::Repair(Repairs {
            targets: [("alpha".into(), Some(a))].into(),
            ..Repairs::default()
        }),
    )?;
    store.apply(&legacy)?;
    let old = store.publish("Paper", &[b])?.catalog.projects.remove(0);
    let db = &store.registry.db;
    Library::new(SqliteStore::open_existing(db)?).move_to_trash(&[a])?;
    let review = store.preview(
        &old,
        Change::Repair(Repairs {
            targets: [("alpha".into(), Some(b))].into(),
            ..Repairs::default()
        }),
    )?;
    fs::write(&path, b"modified")?;
    assert!(store.apply(&review).is_err());
    fs::write(&path, b"saved")?;
    let after = store.apply(&review)?.projects.remove(0);
    assert_eq!(after.keys, old.keys);
    assert!(after.stale_keys(db)?.is_empty());
    assert_eq!(after.source_key("alpha"), old.keys[1]);
    assert_eq!(store.publish("Paper", &[b])?.added, 0);
    assert_eq!(fs::read(&path)?, b"saved");
    Ok(())
}

#[test]
fn offline_pending_project_keeps_unrelated_membership_and_active_selection() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("a.json");
    let mut after = store.create("A", &path, Format::CslJson)?;
    let works = SqliteStore::read_selection(&store.registry.db, &[a])?;
    let export = quarto::prepare(&works)?;
    after.projects[0].ids.push(a);
    after.projects[0].keys = keys(&works);
    after.projects[0].digest = digest(export.content().as_bytes());
    fs::write(
        store.catalog_path()?.with_extension("pending"),
        serde_json::to_vec(&after)?,
    )?;
    fs::remove_file(&path)?;
    let other = dir.path().join("b.json");
    store.create("B", &other, Format::CslJson)?;
    store.publish("B", &[b])?;
    assert!(!path.exists());
    fs::write(&path, export.content())?;
    let reopened = store.load()?;
    assert_eq!(reopened.active.as_deref(), Some("B"));
    assert_eq!(reopened.projects[0], after.projects[0]);
    assert_eq!(reopened.projects[1].ids, [b]);
    Ok(())
}

#[test]
fn explicit_csl_binding_keeps_its_key_and_bib_rejects_it_without_writing() -> Test {
    for format in [Format::CslJson, Format::BibTex, Format::BibLaTex] {
        let dir = tempfile::tempdir()?;
        let (store, id, _) = fixture(dir.path())?;
        let path = dir.path().join(format!("refs.{}", format.extension()));
        let before = store.create("Review", &path, format)?.projects.remove(0);
        let bytes = fs::read(&path)?;
        let change = Change::Repair(Repairs {
            targets: [("raw%1".to_owned(), Some(id))].into(),
            ..Repairs::default()
        });
        let review = store.preview(&before, change);
        if format == Format::CslJson {
            let after = store.apply(&review?)?.projects.remove(0);
            assert_eq!(after.keys, ["raw%1"]);
            assert_eq!(store.publish("Review", &[id])?.text, "[@raw%1]");
            assert_eq!(
                quarto::existing::keys(format, &fs::read_to_string(&path)?)?,
                after.keys
            );
        } else {
            assert!(review.is_err());
            assert_eq!(fs::read(path)?, bytes);
        }
    }
    Ok(())
}

#[test]
fn repair_never_reassigns_a_public_id_even_when_its_owner_is_missing() -> Test {
    for manuscript in [false, true] {
        let dir = tempfile::tempdir()?;
        let (store, a, b) = fixture(dir.path())?;
        let path = dir.path().join(if manuscript {
            "draft.docx"
        } else {
            "refs.json"
        });
        if manuscript {
            fs::write(&path, b"draft")?;
            store.enroll("Paper", &path, ProjectFormat::Word, None, Syntax::Standard)?;
        } else {
            store.create("Paper", &path, Format::CslJson)?;
        }
        let original = store.publish("Paper", &[a])?.catalog;
        let bytes = fs::read(&path)?;
        let project = original.active().ok_or(LOCAL)?;
        let patch = || {
            Change::Repair(Repairs {
                targets: [(project.keys[0].clone(), Some(b))].into(),
                ..Repairs::default()
            })
        };
        assert_eq!(store.preview(project, patch()).err(), Some(KEY));
        Library::new(SqliteStore::open_existing(&store.registry.db)?).move_to_trash(&[a])?;
        assert_eq!(store.preview(project, patch()).err(), Some(KEY));
        assert_eq!(store.load()?, original);
        assert_eq!(fs::read(&path)?, bytes);
    }
    Ok(())
}

#[test]
fn recording_and_repair_share_the_same_verified_public_ids() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let db = &store.registry.db;
    store.create("Article", &dir.path().join("refs.json"), Format::CslJson)?;
    let output = store.publish("Article", &[a, b])?;
    let mut project = output.catalog.active().ok_or(KEY)?.clone();
    project
        .labels
        .insert(project.keys[0].clone(), "\u{5c71}\u{7530}".into());
    let rows = project.verified_references(db)?;
    assert_eq!(rows.len(), 2);
    let entry = references::Entry::new(&project.keys[0], &rows[0])?;
    assert_eq!(
        references::match_entries(db, &[entry])?,
        [(project.keys[0].clone(), Some(a))]
    );
    project.ids.swap(0, 1);
    assert!(project.verified_references(db)?.is_empty());
    assert_eq!(project.stale_keys(db)?, project.keys);
    project.keys.pop();
    assert!(project.verified_references(db).is_err());
    Ok(())
}

#[test]
fn startup_refresh_skips_manuscripts_without_competing_with_a_copy() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let startup = Batch {
        all: true,
        ..Batch::default()
    };
    assert!(store.registry.refresh_projects(&startup)?.is_empty());
    assert!(!store.registry.projects.exists());
    let path = dir.path().join("draft.docx");
    fs::write(&path, b"draft")?;
    store.enroll("Draft", &path, ProjectFormat::Word, None, Syntax::Standard)?;
    let lock = store.lock()?;
    assert!(store.registry.refresh_projects(&startup)?.is_empty());
    assert_eq!(store.publish("Draft", &[a]).err(), Some(LOCAL));
    drop(lock);
    assert_eq!(store.publish("Draft", &[a])?.added, 1);
    let _lock = store.lock()?;
    assert!(store.registry.refresh_projects(&startup)?.is_empty());
    assert_eq!(fs::read(path)?, b"draft");
    Ok(())
}

#[test]
fn committed_projects_are_readable_during_writes_without_replaying_recovery() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let path = dir.path().join("refs.json");
    store.create("Paper", &path, Format::CslJson)?;
    let expected = store.publish("Paper", &[a])?.catalog;
    let _lock = store.lock()?;
    assert_eq!(store.published()?, expected);
    let pending = store.catalog_path()?.with_extension("pending");
    fs::write(&pending, b"interrupted publication")?;
    assert_eq!(store.published(), Err(BUSY));
    let startup = Batch {
        all: true,
        ..Batch::default()
    };
    assert_eq!(store.registry.refresh_projects(&startup).err(), Some(LOCAL));
    assert_eq!(fs::read(pending)?, b"interrupted publication");
    Ok(())
}

#[test]
fn repeated_copies_skip_formatting_only_for_the_same_confirmed_publication() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("refs.json");
    store.create("Paper", &path, Format::CslJson)?;
    let before = manage::formats();
    let first = store.publish("Paper", &[a, b])?;
    let count = manage::formats();
    assert_eq!(count, before + 1);
    let checks = super::super::destination::checks();
    let next = store.publish("Paper", &[a, b, a])?;
    assert_eq!(super::super::destination::checks() - checks, 1);
    assert_eq!(next.text, first.text);
    assert_eq!(next.added, 0);
    let other = store.publish_with("Paper", &[b], Some("p. 3"))?;
    assert!(other.text.ends_with(", p. 3]"));
    assert_eq!(manage::formats(), count);

    // A change outside the copied subset must still update the complete file.
    let db = &store.registry.db;
    let old = SqliteStore::read_selection(db, &[a])?.remove(0);
    let mut revised = old.bibliography.clone();
    revised.title = "A revised title".into();
    Library::new(SqliteStore::open_existing(db)?).edit(&old, &revised)?;
    store.publish("Paper", &[b])?;
    assert_eq!(manage::formats(), count + 1);
    assert!(fs::read_to_string(&path)?.contains("A revised title"));
    let prior = fs::metadata(&path)?.modified()?;
    let mut bytes = fs::read(&path)?;
    bytes[1] ^= 1;
    fs::write(&path, &bytes)?;
    fs::OpenOptions::new()
        .write(true)
        .open(&path)?
        .set_modified(prior)?;
    assert!(matches!(store.publish("Paper", &[b]), Err(EXTERNAL)));
    assert_eq!(fs::read(path)?, bytes);
    Ok(())
}

#[test]
fn process_exit_after_bibliography_rename_recovers_membership_without_rewriting() -> Test {
    use crate::interruption;

    if interruption::child() {
        let root = std::env::current_dir()?;
        let db = root.join("library.sqlite3");
        let ids = Library::new(SqliteStore::open_existing(&db)?)
            .list()?
            .into_iter()
            .map(|work| work.id)
            .collect::<Vec<_>>();
        Store::at(&root, &db)?.publish("Paper", &ids)?;
        return Err("catalog update finished".into());
    }
    for edited in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let (store, a, b) = fixture(root)?;
        let path = root.join("refs.json");
        store.create("Paper", &path, Format::CslJson)?;
        let before = store.publish("Paper", &[a])?.catalog;
        let old = store.preview(before.active().ok_or(LOCAL)?, Change::Add(vec![b]))?;
        let catalog = store.catalog_path()?;
        let pending = catalog.with_extension("pending");
        interruption::interrupt(root, "output")?;
        assert!(pending.exists());
        assert_eq!(Store::committed(&catalog)?, before);
        assert_eq!(store.published(), Err(BUSY));
        let bytes = fs::read_to_string(&path)?;
        let keys = quarto::existing::keys(Format::CslJson, &bytes)?;
        assert_eq!(keys, [public_id(&store, a)?, public_id(&store, b)?]);
        let reopened = Store::at(root, &store.registry.db)?;
        if edited {
            fs::write(&path, "author edits")?;
            assert_eq!(reopened.load()?, before);
            assert!(matches!(reopened.publish("Paper", &[b]), Err(EXTERNAL)));
            assert_eq!(fs::read_to_string(&path)?, "author edits");
        } else {
            // Identical bytes alone would not detect a second replacement.
            fs::File::options()
                .write(true)
                .open(&path)?
                .set_modified(std::time::UNIX_EPOCH)?;
            let modified = path.metadata()?.modified()?;
            let recovered = reopened.load()?;
            let project = recovered.active().ok_or(LOCAL)?;
            assert_eq!(project.ids, [a, b]);
            assert_eq!(project.keys, keys);
            assert_eq!(project.digest, digest(bytes.as_bytes()));
            assert_eq!(reopened.apply(&old), Err(CHANGED));
            assert_eq!(reopened.publish("Paper", &[b])?.added, 0);
            assert_eq!(reopened.published()?, recovered);
            assert_eq!(fs::read_to_string(&path)?, bytes);
            assert_eq!(path.metadata()?.modified()?, modified);
        }
        assert!(!pending.exists());
    }
    Ok(())
}
