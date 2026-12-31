use super::*;

#[test]
fn proof_requires_review_for_changes_but_allows_unchanged_copies() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("draft.json");
    store.create("Paper", &path, Format::CslJson)?;
    let first = store.publish("Paper", &[a])?.catalog;
    let writing = store.configure(first.active().ok_or(LOCAL)?, Setting::Auto(true))?;
    let next = store.configure(writing.active().ok_or(LOCAL)?, Setting::Stage(Stage::Proof))?;
    let proof = next.active().ok_or(LOCAL)?;
    assert_eq!(proof.stage, Stage::Proof);
    assert!(!proof.auto);
    assert_eq!(
        store.configure(proof, Setting::Auto(true)),
        Err("project-proof")
    );
    let bytes = fs::read(&path)?;
    assert_eq!(
        store.publish("Paper", &[a])?.text,
        format!("[@{}]", proof.keys[0])
    );
    assert_eq!(store.publish("Paper", &[b]).err(), Some("project-proof"));
    assert_eq!(store.load()?, next);
    assert_eq!(fs::read(&path)?, bytes);
    let review = store.preview(proof, Change::Add(vec![b]))?;
    let both = store.apply(&review)?;
    assert_eq!(both.projects[0].ids, [a, b]);
    let mut library = Library::new(SqliteStore::open_existing(&store.registry.db)?);
    let old = SqliteStore::read_selection(&store.registry.db, &[a])?.remove(0);
    let mut edited = old.bibliography.clone();
    edited.title = "Needs review".into();
    library.edit(&old, &edited)?;
    let (_, pending) = store.after_edit(a)?;
    assert_eq!(pending, ["Paper"]);
    assert_eq!(store.publish("Paper", &[a]).err(), Some("project-proof"));
    assert!(!fs::read_to_string(&path)?.contains("Needs review"));
    let review = store.preview(&both.projects[0], Change::Refresh)?;
    let revised = store.apply(&review)?;
    assert!(fs::read_to_string(&path)?.contains("Needs review"));
    let reopened = store.configure(&revised.projects[0], Setting::Stage(Stage::Writing))?;
    assert!(!reopened.projects[0].auto);
    Ok(())
}

#[test]
fn archiving_pins_the_verified_bibliography_until_explicit_reopening() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("submission.bib");
    store.create("Paper", &path, Format::BibLaTex)?;
    let first = store.publish("Paper", &[a])?.catalog;
    let writing = store.configure(&first.projects[0], Setting::Auto(true))?;
    let original = fs::read(&path)?;
    let old_review = store.preview(&writing.projects[0], Change::Remove(a))?;
    let archive = Setting::Stage(Stage::Archived);
    fs::write(&path, "% pending external edit")?;
    assert!(
        store
            .configure(&writing.projects[0], archive.clone())
            .is_err()
    );
    fs::write(&path, &original)?;
    let catalog = store.configure(&writing.projects[0], archive)?;
    let frozen = catalog.active().ok_or(LOCAL)?;
    assert!(!frozen.auto);
    assert_eq!(store.load()?, catalog);
    assert_eq!(store.apply(&old_review), Err(CHANGED));
    assert_eq!(
        store.configure(frozen, Setting::Auto(true)),
        Err("project-frozen")
    );
    assert_eq!(
        store.configure(frozen, Setting::Stage(Stage::Proof)),
        Err("project-frozen")
    );
    assert_eq!(store.publish("Paper", &[a])?.added, 0);
    assert_eq!(store.publish("Paper", &[b]).err(), Some("project-frozen"));
    let review = store.preview(frozen, Change::Remove(a))?;
    assert_eq!(store.apply(&review), Err("project-frozen"));
    let mut library = Library::new(SqliteStore::open_existing(&store.registry.db)?);
    let old = SqliteStore::read_selection(&store.registry.db, &[a])?.remove(0);
    let mut edited = old.bibliography.clone();
    edited.title = "Later revision".into();
    library.edit(&old, &edited)?;
    let (_, pending) = store.after_edit(a)?;
    assert!(pending.is_empty());
    assert_eq!(store.publish("Paper", &[a]).err(), Some("project-frozen"));
    assert_eq!(fs::read(&path)?, original);
    assert_eq!(store.load()?, catalog);
    let reopened = store.configure(frozen, Setting::Stage(Stage::Writing))?;
    assert!(!reopened.projects[0].auto);
    assert_eq!(store.publish("Paper", &[b])?.added, 1);
    assert!(fs::read_to_string(&path)?.contains("Later revision"));
    Ok(())
}

#[test]
fn a_relocated_seed_stays_protected_in_every_stage_even_if_the_old_path_is_missing() -> Test {
    for stage in [Stage::Writing, Stage::Proof, Stage::Archived] {
        let dir = tempfile::tempdir()?;
        let (store, a, b) = fixture(dir.path())?;
        let source = dir.path().join("name.bib");
        let moved = dir.path().join("moved.bib");
        let original = "% custom\r\n@book{External, title={Book}}\r\n";
        fs::write(&source, original)?;
        let seed = inspect(&source, Format::BibTex)?;
        store.adopt("Paper", &source, Format::BibTex, &seed)?;
        let catalog = store.publish("Paper", &[a])?.catalog;
        let before = store.configure(&catalog.projects[0], Setting::Stage(stage))?;
        let bytes = fs::read(&source)?;
        fs::rename(&source, &moved)?;
        assert!(store.publish("Paper", &[b]).is_err());
        let after = store.configure(&before.projects[0], Setting::Relocate(moved.clone()))?;
        let selected = after.active().ok_or(LOCAL)?;
        assert_eq!(selected.stage, stage);
        assert_eq!(selected.path, moved.canonicalize()?);
        assert_eq!(selected.seed, before.projects[0].seed);
        assert_eq!(fs::read(&moved)?, bytes);
        assert_eq!(store.load()?, after);
        assert!(!source.exists());
        store.configure(selected, Setting::Stage(Stage::Writing))?;
        assert_eq!(store.publish("Paper", &[b])?.added, 1);
        assert!(fs::read_to_string(&moved)?.starts_with(original));
        assert!(!source.exists());
    }
    Ok(())
}

#[test]
fn relocation_requires_matching_unclaimed_bytes_and_rejects_stale_approval() -> Test {
    use super::super::super::Source;
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let source = dir.path().join("paper.json");
    store.create("Paper", &source, Format::CslJson)?;
    let paper = store.publish("Paper", &[a])?.catalog.projects.remove(0);
    let bytes = fs::read(&source)?;
    let other = dir.path().join("other.json");
    store.create("Other", &other, Format::CslJson)?;
    let before = store.publish("Other", &[a])?.catalog;
    let wrong_ext = dir.path().join("other.bib");
    let changed = dir.path().join("edited.json");
    let missing = dir.path().join("missing.json");
    let protected = store.registry.projects.join("profile.json");
    let tracked = dir.path().join("tracked.json");
    let works = SqliteStore::read_selection(&store.registry.db, &[a])?;
    let export = quarto::prepare(&works)?;
    export.save(&tracked)?;
    store
        .registry
        .track(&tracked, Source::Fixed(vec![a.0]), &works, &export)?;
    fs::write(&wrong_ext, &bytes)?;
    fs::write(&protected, &bytes)?;
    fs::write(&changed, "[]")?;
    let try_path = |p: &Path| store.configure(&paper, Setting::Relocate(p.into()));
    for invalid in [
        &other, &wrong_ext, &changed, &missing, &protected, &tracked, &source,
    ] {
        assert_eq!(try_path(invalid), Err("project-moved-conflict"));
    }
    #[cfg(unix)]
    {
        let link = dir.path().join("external.json");
        let target = dir.path().join("target.json");
        fs::write(&target, &bytes)?;
        std::os::unix::fs::symlink(target, &link)?;
        assert_eq!(try_path(&link), Err("project-moved-conflict"));
    }
    assert_eq!(store.load()?, before);
    assert_eq!(fs::read(&source)?, bytes);
    assert_eq!(fs::read(&other)?, bytes);
    assert!(!missing.exists());
    let approved = dir.path().join("approved.json");
    fs::write(&approved, &bytes)?;
    let busy = store.registry.lock()?;
    assert!(try_path(&approved).is_err());
    drop(busy);
    let moved = try_path(&approved)?;
    assert_eq!(moved.active, before.active);
    assert_eq!(try_path(&source), Err(CHANGED));
    assert_eq!(fs::read(&approved)?, bytes);
    assert_eq!(fs::read(&source)?, bytes);
    Ok(())
}

#[test]
fn old_catalogs_default_to_writing_and_invalid_auto_combinations_are_rejected() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, _, _) = fixture(dir.path())?;
    let created = store.create("Before", &dir.path().join("book.json"), Format::CslJson)?;
    let mut prior = serde_json::to_value(&created)?;
    prior["projects"][0]
        .as_object_mut()
        .ok_or(LOCAL)?
        .remove("stage");
    fs::write(store.catalog_path()?, serde_json::to_vec(&prior)?)?;
    assert_eq!(store.load()?.projects[0].stage, Stage::Writing);
    prior["projects"][0]["stage"] = serde_json::to_value(Stage::Proof)?;
    prior["projects"][0]["auto"] = true.into();
    fs::write(store.catalog_path()?, serde_json::to_vec(&prior)?)?;
    assert_eq!(store.load(), Err(LOCAL));
    Ok(())
}

#[test]
fn opting_in_creates_only_the_filter_and_changed_filters_block_copy() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let file = dir.path().join("refs.json");
    let yaml = dir.path().join("_quarto.yml");
    let script = dir.path().join("scrinium.lua");
    let original = "filters: [custom.lua]\n";
    fs::write(&yaml, original)?;
    let created = store.create("Draft", &file, Format::CslJson)?;
    assert!(!created.projects[0].labeled);
    assert!(!script.exists());

    let first = store.configure(&created.projects[0], Setting::Labeled(true))?;
    assert!(first.projects[0].labeled);
    assert_eq!(fs::read_to_string(&script)?, quarto::FILTER_LUA);
    assert_eq!(fs::read_to_string(&file)?, "[]\n");
    assert_eq!(store.load()?, first);
    assert_eq!(fs::read_to_string(&yaml)?, original);
    let current = store.publish("Draft", &[a])?.catalog;
    let data = fs::read(&file)?;
    fs::write(&script, "local customization")?;
    assert_eq!(
        store.publish("Draft", &[a]).err(),
        Some("project-labels-error")
    );
    assert_eq!(
        store.publish("Draft", &[b]).err(),
        Some("project-labels-error")
    );
    assert_eq!(store.load()?, current);
    assert_eq!(fs::read(&file)?, data);
    let standard = store.configure(&current.projects[0], Setting::Labeled(false))?;
    assert!(!standard.projects[0].labeled);
    assert_eq!(fs::read_to_string(&script)?, "local customization");
    assert_eq!(
        store.configure(&standard.projects[0], Setting::Labeled(true)),
        Err("project-labels-error")
    );
    assert_eq!(store.load()?, standard);
    assert_eq!(fs::read_to_string(&script)?, "local customization");
    assert_eq!(fs::read_to_string(&yaml)?, original);
    Ok(())
}

#[test]
fn filters_require_explicit_consent_in_a_matching_destination() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, _, _) = fixture(dir.path())?;
    let file = dir.path().join("refs.bib");
    let script = dir.path().join("scrinium.lua");
    let created = store.create("Draft", &file, Format::BibTex)?;
    let proof = store.configure(&created.projects[0], Setting::Stage(Stage::Proof))?;
    assert_eq!(
        store.configure(&created.projects[0], Setting::Labeled(true)),
        Err(CHANGED)
    );
    assert_eq!(
        store.configure(&proof.projects[0], Setting::Labeled(true)),
        Err("project-proof")
    );
    assert!(!script.exists());
    let writing = store.configure(&proof.projects[0], Setting::Stage(Stage::Writing))?;
    fs::write(&script, quarto::FILTER_LUA)?;
    let enabled = store.configure(&writing.projects[0], Setting::Labeled(true))?;
    let moved = dir.path().join("elsewhere");
    fs::create_dir(&moved)?;
    let target = moved.join("moved.bib");
    fs::copy(&file, &target)?;
    let relocate = || store.configure(&enabled.projects[0], Setting::Relocate(target.clone()));
    assert_eq!(relocate(), Err("project-labels-error"));
    assert_eq!(store.load()?, enabled);
    let relocated_script = moved.join("scrinium.lua");
    assert!(!relocated_script.exists());
    fs::copy(&script, &relocated_script)?;
    assert!(relocate()?.projects[0].labeled);
    Ok(())
}

#[cfg(unix)]
#[test]
fn matching_or_dangling_filter_symlinks_are_never_accepted() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, _, _) = fixture(dir.path())?;
    let file = dir.path().join("refs.json");
    let script = dir.path().join("scrinium.lua");
    let target = dir.path().join("other.lua");
    let created = store.create("Draft", &file, Format::CslJson)?;
    std::os::unix::fs::symlink(&target, &script)?;
    let enable = || store.configure(&created.projects[0], Setting::Labeled(true));
    assert_eq!(enable(), Err("project-labels-error"));
    assert!(!target.exists());
    fs::write(&target, quarto::FILTER_LUA)?;
    assert_eq!(enable(), Err("project-labels-error"));
    assert_eq!(store.load()?, created);
    assert!(script.is_symlink());
    Ok(())
}

#[test]
fn project_label_is_copy_only_and_does_not_rewrite_or_rebind_the_id() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let file = dir.path().join("refs.json");
    let catalog = store.create("A", &file, Format::CslJson)?;
    store.configure(&catalog.projects[0], Setting::Labeled(true))?;
    let published = store.publish("A", &[a])?;
    let project = &published.catalog.projects[0];
    let key = &project.keys[0];
    let data = fs::read(&file)?;
    assert!(reference_domain::citation_token(key).is_some());
    let label = "\u{5c71}\u{7530} 2026";
    let updated = store.configure(project, Setting::Label(key.clone(), Some(label.into())))?;
    let result = store.publish_with("A", &[a], Some("p. 42"))?;
    assert_eq!(
        result.text,
        format!("[@{{{key}--\u{5c71}\u{7530}-2026}}, p. 42]")
    );
    assert_eq!(result.added, 0);
    assert_eq!(fs::read(&file)?, data);
    let cleared = store.configure(
        &updated.projects[0],
        Setting::Label(key.clone(), Some(String::new())),
    )?;
    assert_eq!(store.publish("A", &[a])?.text, format!("[@{key}]"));
    store.configure(&cleared.projects[0], Setting::Label(key.clone(), None))?;
    assert_eq!(store.publish("A", &[a])?.text, published.text);
    let rebind = Repairs {
        targets: [(key.clone(), Some(b))].into(),
        ..Default::default()
    };
    assert_eq!(
        store.preview(project, Change::Repair(rebind)).err(),
        Some(KEY)
    );
    assert_eq!(fs::read(&file)?, data);
    Ok(())
}
