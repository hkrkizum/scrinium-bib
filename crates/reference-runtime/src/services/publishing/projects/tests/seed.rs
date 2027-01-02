use super::*;

#[test]
fn an_adopted_bibliography_returns_to_its_exact_original_after_removal() -> Test {
    for (format, original) in [
        (
            Format::CslJson,
            "\u{feff}[{\"type\":\"book\",\"id\":42,\"custom\":1.00}]\r\n",
        ),
        (
            Format::BibTex,
            "% Header\n@book{42,title={Book}}\n% Trailer",
        ),
        (
            Format::BibLaTex,
            "@string{x=\"Name\"}\n@online{42, title=x}",
        ),
    ] {
        let dir = tempfile::tempdir()?;
        let (store, a, _) = fixture(dir.path())?;
        let path = dir
            .path()
            .join("previous")
            .with_extension(format.extension());
        fs::write(&path, original)?;
        let seed = inspect(&path, format)?;
        assert_eq!(seed.keys, ["42"]);
        assert!(SqliteStore::export_identity(&store.registry.db).is_err());
        let first = store.adopt(" Review ", &path, format, &seed)?;
        assert_eq!(first.active().ok_or(LOCAL)?.count(), 1);
        assert_eq!(first.active().ok_or(LOCAL)?.all_keys(), ["42"]);
        assert_eq!(first, store.load()?);
        assert_eq!(fs::read_to_string(&path)?, original);
        let added = store.publish("Review", &[a])?;
        assert_eq!(added.added, 1);
        let key = public_id(&store, a)?;
        assert_eq!(added.text, format!("[@{key}]"));
        let reopened = Store::at(dir.path(), &store.registry.db)?;
        let both = reopened.load()?;
        let project = both.active().ok_or(LOCAL)?;
        assert_eq!(project.count(), 2);
        assert_eq!(project.all_keys(), ["42", key.as_str()]);
        assert_eq!(project.ids, [a]);
        let current = fs::read_to_string(&path)?;
        assert_eq!(
            quarto::existing::keys(format, &current)?,
            project.all_keys()
        );
        assert_eq!(reopened.publish("Review", &[a])?.added, 0);
        assert_eq!(fs::read_to_string(&path)?, current);
        let reviewed = reopened.preview(project, Change::Remove(a))?;
        assert_eq!(reviewed.keys(), ["42"]);
        assert_eq!(reviewed.key_changes(), (vec![], vec![key.as_str()]));
        assert_eq!(reopened.apply(&reviewed)?, first);
        assert_eq!(fs::read_to_string(&path)?, original);
    }
    Ok(())
}

#[test]
fn preview_cannot_authorize_another_path_format_or_revision() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, _, _) = fixture(dir.path())?;
    let path = dir.path().join("before.bib");
    let other = dir.path().join("other.bib");
    let original = "@article{Original,title={One}}\n";
    fs::write(&path, original)?;
    fs::write(&other, original)?;
    let seed = inspect(&path, Format::BibTex)?;
    assert!(store.adopt("X", &other, Format::BibTex, &seed).is_err());
    assert!(store.adopt("X", &path, Format::BibLaTex, &seed).is_err());
    let revised = original.replace("One", "Two");
    fs::write(&path, &revised)?;
    assert!(store.adopt("X", &path, Format::BibTex, &seed).is_err());
    assert_eq!(fs::read_to_string(&path)?, revised);
    assert_eq!(store.load()?, Catalog::default());
    assert!(SqliteStore::export_identity(&store.registry.db).is_err());
    assert!(inspect(&path, Format::CslJson).is_err());
    assert!(inspect(dir.path(), Format::BibTex).is_err());
    assert!(inspect(Path::new("before.bib"), Format::BibTex).is_err());
    fs::write(&path, "@book{unfinished")?;
    assert!(inspect(&path, Format::BibTex).is_err());
    Ok(())
}

#[test]
fn adoption_never_steals_project_registry_profile_or_export_paths() -> Test {
    use super::super::super::Source;
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    for name in [
        "projects/other/authorized.json",
        "exports/history.json",
        "backup-history/old.json",
        "style-repository.json",
        "styles/index.json",
    ] {
        let path = dir.path().join(name);
        fs::create_dir_all(path.parent().ok_or(LOCAL)?)?;
        fs::write(&path, "[]")?;
        let seed = inspect(&path, Format::CslJson)?;
        assert!(store.adopt("X", &path, Format::CslJson, &seed).is_err());
        assert_eq!(fs::read_to_string(&path)?, "[]");
    }
    let first = dir.path().join("new.json");
    let active = store.create("New", &first, Format::CslJson)?;
    let seed = inspect(&first, Format::CslJson)?;
    assert!(
        store
            .adopt("Other", &first, Format::CslJson, &seed)
            .is_err()
    );
    let second = dir.path().join("existing.json");
    fs::write(&second, "[]")?;
    let next = inspect(&second, Format::CslJson)?;
    assert!(store.adopt("new", &second, Format::CslJson, &next).is_err());
    let busy = store.lock()?;
    assert!(
        store
            .adopt("Next", &second, Format::CslJson, &next)
            .is_err()
    );
    drop(busy);
    let tracked = dir.path().join("manual.json");
    let works = SqliteStore::read_selection(&store.registry.db, &[a])?;
    let export = quarto::prepare(&works)?;
    export.save(&tracked)?;
    store
        .registry
        .track(&tracked, Source::Fixed(vec![a.0]), &works, &export)?;
    let external = inspect(&tracked, Format::CslJson)?;
    assert!(
        store
            .adopt("Next", &tracked, Format::CslJson, &external)
            .is_err()
    );
    assert_eq!(store.load()?, active);
    assert_eq!(fs::read_to_string(&tracked)?, export.content());
    Ok(())
}

#[test]
fn collisions_external_edits_and_a_damaged_seed_block_updates() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("external.bib");
    let original = format!(
        "@article{{{}, title={{A}}}}\n",
        public_id(&store, a)?.to_ascii_uppercase()
    );
    fs::write(&path, &original)?;
    let seed = inspect(&path, Format::BibTex)?;
    let catalog = store.adopt("Review", &path, Format::BibTex, &seed)?;
    assert_eq!(store.publish("Review", &[b, a]).err(), Some(KEY));
    assert_eq!(store.load()?, catalog);
    assert_eq!(fs::read_to_string(&path)?, original);
    let published = store.publish("Review", &[b])?;
    let bytes = fs::read(&path)?;
    fs::write(&path, original)?;
    assert!(
        published
            .catalog
            .active()
            .ok_or(LOCAL)?
            .verify_output()
            .is_err()
    );
    assert_eq!(store.publish("Review", &[b]).err(), Some(EXTERNAL));
    fs::write(&path, &bytes)?;
    let mut catalog = serde_json::to_value(&published.catalog)?;
    catalog["projects"][0]["seed"]["digest"] = "0".repeat(64).into();
    fs::write(store.catalog_path()?, serde_json::to_vec(&catalog)?)?;
    assert!(store.publish("Review", &[b]).is_err());
    assert_eq!(fs::read(&path)?, bytes);
    Ok(())
}

#[test]
fn adopted_records_count_toward_the_project_limit() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let path = dir.path().join("many.bib");
    let mut text = (0..MAX_WORKS)
        .map(|i| format!("@article{{key{i},title={{v}}}}\n"))
        .collect::<String>();
    fs::write(&path, &text)?;
    let seed = inspect(&path, Format::BibTex)?;
    store.adopt("Full", &path, Format::BibTex, &seed)?;
    assert_eq!(store.publish("Full", &[a]).err(), Some("project-limit"));
    assert_eq!(fs::read_to_string(&path)?, text);
    text.push_str("@article{more,}");
    fs::write(&path, text)?;
    assert_eq!(inspect(&path, Format::BibTex).err(), Some("project-limit"));
    Ok(())
}

#[cfg(unix)]
#[test]
fn inspect_rejects_a_symlink_even_if_it_targets_a_valid_bibliography() -> Test {
    let dir = tempfile::tempdir()?;
    let real = dir.path().join("real.json");
    let link = dir.path().join("link.json");
    fs::write(&real, "[]")?;
    std::os::unix::fs::symlink(real, &link)?;
    assert!(inspect(&link, Format::CslJson).is_err());
    Ok(())
}
