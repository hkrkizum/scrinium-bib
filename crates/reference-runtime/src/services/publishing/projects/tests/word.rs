use super::*;

#[test]
fn syntax_switch_is_local_persistent_and_requires_the_reviewed_manuscript() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("draft.odt");
    fs::write(&path, b"draft")?;
    let custom = Syntax::Custom {
        open: "{{".into(),
        close: "}}".into(),
    };
    store.enroll("Paper", &path, ProjectFormat::Odt, None, custom.clone())?;
    let copied = store.publish_with("Paper", &[a], Some("pp. 45-47"))?;
    let key = public_id(&store, a)?;
    assert_eq!(copied.text, format!("{{{{{key}--alpha, pp. 45-47}}}}"));
    let loaded = store.load()?;
    let original = loaded.active().ok_or(LOCAL)?;
    assert_eq!(original.syntax, custom);
    let removal = store.preview(original, Change::Remove(a))?;
    assert_eq!(removal.excerpts().0.trim(), format!("{{{{{key}}}}}"));
    let updated = store.set_syntax(original, Syntax::Pandoc)?;
    assert_eq!(updated.active().ok_or(LOCAL)?.ids, [a]);
    assert_eq!(store.set_syntax(original, Syntax::Standard), Err(CHANGED));
    assert!(store.apply(&removal).is_err());
    assert_eq!(store.load()?, updated);
    let copy = store.publish_with("Paper", &[a], Some("p. 45"))?;
    assert_eq!(copy.text, format!("[@{{{key}--alpha}}, p. 45]"));
    assert_eq!(copy.added, 0);
    let invalid = Syntax::Custom {
        open: "".into(),
        close: "}}".into(),
    };
    assert_eq!(
        store.set_syntax(updated.active().ok_or(LOCAL)?, invalid),
        Err("project-syntax-error")
    );
    assert_eq!(
        store.publish_with("Paper", &[b], Some("bad")).err(),
        Some("project-invalid-page")
    );
    assert_eq!(store.load()?, updated);
    let quarto = dir.path().join("refs.bib");
    store.create("Analysis", &quarto, Format::BibTex)?;
    let fixed = store.set_syntax(updated.active().ok_or(LOCAL)?, Syntax::Standard)?;
    assert_eq!(fixed.active().ok_or(LOCAL)?.name, "Analysis");
    assert_eq!(fixed.active().ok_or(LOCAL)?.syntax, Syntax::Pandoc);
    assert_eq!(fs::read(&quarto)?, b"");
    assert_eq!(fs::read(&path)?, b"draft");
    Ok(())
}

#[test]
fn quarto_requires_pandoc_and_keeps_its_own_limits() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let path = dir.path().join("refs.json");
    let mut catalog = store.create("Paper", &path, Format::CslJson)?;
    let p = catalog.active().ok_or(LOCAL)?;
    assert_eq!(p.syntax, Syntax::Pandoc);
    assert!(store.set_syntax(p, Syntax::Standard).is_err());
    assert_eq!(store.load()?, catalog);
    catalog.projects[0].syntax = Syntax::Standard;
    assert!(catalog.validate().is_err());
    let copy = store.publish_with("Paper", &[a], Some("p. 45"))?;
    assert_eq!(copy.text, format!("[@{}, p. 45]", public_id(&store, a)?));
    let mut library = Library::new(SqliteStore::open_existing(&store.registry.db)?);
    let long = "k".repeat(reference_word_docx::draft::MAX_MARKER_BYTES);
    let id = library.register(&long, &samples(None)?[0].bibliography)?;
    assert_eq!(
        store.publish("Paper", &[id])?.text,
        format!("[@{}]", public_id(&store, id)?)
    );
    let old = store.load()?;
    assert_eq!(
        store.publish_with("Paper", &[id, a], Some("p. 2")).err(),
        Some("project-invalid-page")
    );
    assert_eq!(store.load()?, old);
    Ok(())
}

#[test]
fn catalog_separates_read_only_docx_targets_from_legacy_bibliographies() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, _, _) = fixture(dir.path())?;
    let path = dir.path().join("refs.json");
    let catalog = store.create("Paper", &path, Format::CslJson)?;
    let mut json = serde_json::to_value(&catalog)?;
    let original = &json["projects"][0];
    assert_eq!(original["format"], "csl_json");
    assert!(original.get("word_identity").is_none());
    let entry = &mut json["projects"][0];
    entry["format"] = "word".into();
    entry["path"] = serde_json::to_value(dir.path().join("draft.docx"))?;
    entry["digest"] = digest(b"").into();
    entry["word_identity"] = SqliteStore::bind_word(&store.registry.db)?.into();
    let catalog: Catalog = serde_json::from_value(json)?;
    catalog.validate()?;
    assert_eq!(catalog.active().ok_or(LOCAL)?.format.label(), "DOCX");
    Ok(())
}

#[test]
fn word_copy_retains_local_membership_after_edits_and_never_writes_the_docx() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let doc = dir.path().join("draft.DOCX");
    fs::write(&doc, b"draft")?;
    let active = store.enroll("Paper", &doc, ProjectFormat::Word, None, Syntax::Standard)?;
    let current = active.active().ok_or(LOCAL)?;
    assert!(current.is_manuscript());
    assert_eq!(
        current.word_identity,
        Some(SqliteStore::word_identity(&store.registry.db)?)
    );
    let grouped = store.publish("Paper", &[b, a, b])?;
    let first = public_id(&store, a)?;
    let second = public_id(&store, b)?;
    assert_eq!(
        grouped.text,
        format!("[[cite:{second}--\u{5c71}\u{7530}2024; {first}--alpha]]")
    );
    assert_eq!(grouped.added, 2);
    assert_eq!(fs::read(&doc)?, b"draft");
    fs::write(&doc, b"author saved changes")?;
    let again = store.publish("Paper", &[a])?;
    assert_eq!(again.added, 0);
    assert_eq!(again.text, format!("[[cite:{first}--alpha]]"));
    let p = again.catalog.active().ok_or(LOCAL)?;
    assert_eq!(p.ids, [b, a]);
    assert_eq!(store.load()?, again.catalog);
    assert!(store.after_edit(a)?.1.is_empty());
    assert!(store.configure(p, Setting::Auto(true)).is_err());
    assert!(
        store
            .configure(p, Setting::Relocate(dir.path().join("renamed.bib")))
            .is_err()
    );
    assert!(store.prepare(p, &Change::Refresh).is_err());
    let removal = store.preview(p, Change::Remove(a))?;
    assert_eq!(removal.keys(), [second]);
    assert_eq!(store.apply(&removal)?.active().ok_or(LOCAL)?.ids, [b]);
    assert!(store.apply(&removal).is_err());
    assert_eq!(fs::read(&doc)?, b"author saved changes");
    store.create("Quarto", &dir.path().join("refs.bib"), Format::BibTex)?;
    assert_eq!(store.publish("Paper", &[a]).err(), Some(CHANGED));
    let reopened = store.select(Some("Paper"))?;
    assert_eq!(reopened.active().ok_or(LOCAL)?.ids, [b]);
    fs::remove_file(&doc)?;
    assert!(store.publish("Paper", &[a]).is_err());
    assert!(!doc.exists());
    assert_eq!(store.load()?, reopened);
    Ok(())
}

#[test]
fn invalid_word_registration_is_rejected_and_local_aliases_cannot_collide() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let file = dir.path().join("file.json");
    fs::write(&file, b"[]")?;
    let doc = dir.path().join("draft.docx");
    for invalid in [&file, &doc] {
        assert!(
            store
                .enroll(
                    "Paper",
                    invalid,
                    ProjectFormat::Word,
                    None,
                    Syntax::Standard
                )
                .is_err()
        );
    }
    assert!(!doc.exists());
    fs::write(&doc, b"draft")?;
    store.enroll("Paper", &doc, ProjectFormat::Word, None, Syntax::Standard)?;
    assert!(
        store
            .enroll("Other", &doc, ProjectFormat::Word, None, Syntax::Standard)
            .is_err()
    );
    let mut library = Library::new(SqliteStore::open_existing(&store.registry.db)?);
    let clash = library.register("q266d8055c0b1dd795", &samples(None)?[0].bibliography)?;
    store.publish("Paper", &[b])?;
    let catalog = store.publish("Paper", &[a, clash])?.catalog;
    assert_eq!(
        catalog.projects[0].keys,
        [
            public_id(&store, b)?,
            public_id(&store, a)?,
            public_id(&store, clash)?
        ]
    );
    assert!(
        store
            .configure(&catalog.projects[0], Setting::Labeled(true))
            .is_err()
    );
    assert!(!dir.path().join("scrinium.lua").exists());
    assert_eq!(store.load()?, catalog);
    for key in [
        "auto",
        "labeled",
        "path",
        "format",
        "syntax",
        "word_identity",
        "digest",
    ] {
        let mut json = serde_json::to_value(&catalog)?;
        json["projects"][0][key] = match key {
            "auto" | "labeled" => true.into(),
            "path" => serde_json::to_value(&file)?,
            "format" => "csl_json".into(),
            "syntax" => serde_json::to_value(Syntax::Pandoc)?,
            "word_identity" => serde_json::Value::Null,
            _ => String::new().into(),
        };
        let changed: Catalog = serde_json::from_value(json)?;
        assert!(changed.validate().is_err(), "{key}");
    }
    assert_eq!(fs::read(&doc)?, b"draft");
    Ok(())
}

#[test]
fn oversized_word_copy_cannot_change_membership() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let doc = dir.path().join("draft.docx");
    fs::write(&doc, b"draft")?;
    let catalog = store.enroll("Paper", &doc, ProjectFormat::Word, None, Syntax::Standard)?;
    let ids = (1..=21).map(ReferenceId).collect::<Vec<_>>();
    assert_eq!(
        store.publish("Paper", &ids).err(),
        Some("project-word-group-limit")
    );
    assert_eq!(store.load()?, catalog);
    assert_eq!(
        store.publish("Paper", &[a; 21])?.text,
        format!("[[cite:{}--alpha]]", public_id(&store, a)?)
    );
    Ok(())
}

#[test]
fn word_copy_size_includes_brackets_group_delimiters_and_locators() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let doc = dir.path().join("draft.docx");
    fs::write(&doc, b"draft")?;
    let catalog = store.enroll("Paper", &doc, ProjectFormat::Word, None, Syntax::Standard)?;
    // Ordinary copies are bounded by the public ID and the short label.
    // An explicitly bound legacy marker can still reach the size limit.
    let long = "k".repeat(reference_word_docx::draft::MAX_MARKER_BYTES - "[[cite:]]".len());
    let id = Library::new(SqliteStore::open_existing(&store.registry.db)?)
        .register("legacy", &samples(None)?[0].bibliography)?;
    let legacy = store.preview(
        catalog.active().ok_or(LOCAL)?,
        Change::Repair(Repairs {
            targets: [(long, Some(id))].into(),
            ..Repairs::default()
        }),
    )?;
    let catalog = store.apply(&legacy)?;
    assert_eq!(
        store.publish("Paper", &[id, a]).err(),
        Some("project-word-length")
    );
    assert_eq!(store.load()?, catalog);
    assert_eq!(
        store.publish_with("Paper", &[id], Some("p. 5")).err(),
        Some("project-word-length")
    );
    assert_eq!(store.load()?, catalog);
    let good = store.publish("Paper", &[id])?;
    assert_eq!(
        good.text.len(),
        reference_word_docx::draft::MAX_MARKER_BYTES
    );
    let longer = Syntax::Custom {
        open: "{{reference:".into(),
        close: "}}".into(),
    };
    assert_eq!(
        store.set_syntax(good.catalog.active().ok_or(LOCAL)?, longer),
        Err("project-word-length")
    );
    assert_eq!(store.load()?, good.catalog);
    Ok(())
}

#[test]
fn word_membership_can_remove_multiple_missing_records_one_by_one() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let doc = dir.path().join("draft.docx");
    fs::write(&doc, b"draft")?;
    store.enroll("Paper", &doc, ProjectFormat::Word, None, Syntax::Standard)?;
    let mut catalog = store.publish("Paper", &[a, b])?.catalog;
    let mut library = Library::new(SqliteStore::open_existing(&store.registry.db)?);
    library.move_to_trash(&[a, b])?;
    for id in [a, b] {
        let project = catalog.active().ok_or(LOCAL)?;
        let review = store.preview(project, Change::Remove(id))?;
        assert!(review.changed());
        catalog = store.apply(&review)?;
        let after = catalog.active().ok_or(LOCAL)?;
        assert!(!after.ids.contains(&id));
        assert_eq!(after.keys, review.keys());
    }
    assert_eq!(store.load()?.active().ok_or(LOCAL)?.count(), 0);
    assert_eq!(fs::read(&doc)?, b"draft");
    Ok(())
}

#[cfg(unix)]
#[test]
fn word_input_cannot_follow_a_replaced_parent() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let location = dir.path().join("manuscript");
    let moved = dir.path().join("moved");
    fs::create_dir(&location)?;
    let doc = location.join("draft.docx");
    fs::write(&doc, b"draft")?;
    let catalog = store.enroll("Paper", &doc, ProjectFormat::Word, None, Syntax::Standard)?;
    fs::rename(&location, &moved)?;
    std::os::unix::fs::symlink(&moved, &location)?;
    assert!(catalog.active().ok_or(LOCAL)?.verify_output().is_err());
    assert!(store.publish("Paper", &[a]).is_err());
    assert_eq!(store.load()?, catalog);
    Ok(())
}

#[test]
fn invalid_word_fields_block_only_word_publication() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, _) = fixture(dir.path())?;
    let doc = dir.path().join("draft.docx");
    fs::write(&doc, b"draft")?;
    let catalog = store.enroll("Paper", &doc, ProjectFormat::Word, None, Syntax::Standard)?;
    let mut library = Library::new(SqliteStore::open_existing(&store.registry.db)?);
    let mut bibliography = samples(None)?[0].bibliography.clone();
    bibliography.title = "Line one\nLine two".into();
    let bad = library.register("multiline", &bibliography)?;
    assert_eq!(
        store.publish("Paper", &[a, bad]).err(),
        Some("project-word-metadata")
    );
    assert_eq!(store.load()?, catalog);
    store.create("Text", &dir.path().join("refs.json"), Format::CslJson)?;
    assert_eq!(
        store.publish("Text", &[bad])?.text,
        format!("[@{}]", public_id(&store, bad)?)
    );
    Ok(())
}

#[test]
fn word_recopy_checks_current_metadata_of_requested_members_only() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let doc = dir.path().join("draft.docx");
    fs::write(&doc, b"draft")?;
    store.enroll("Paper", &doc, ProjectFormat::Word, None, Syntax::Standard)?;
    let catalog = store.publish("Paper", &[a, b])?.catalog;
    let p = catalog.active().ok_or(LOCAL)?;
    let db = &store.registry.db;
    let mut library = Library::new(SqliteStore::open_existing(db)?);
    let old = SqliteStore::read_selection(db, &[a])?.remove(0);
    let mut edited = old.bibliography.clone();
    edited.title = "First\nSecond".into();
    library.edit(&old, &edited)?;
    assert_eq!(
        store.publish("Paper", &[a]).err(),
        Some("project-word-metadata")
    );
    assert_eq!(
        p.verify_registered(db, &p.keys[0]),
        Err("project-word-metadata")
    );
    p.verify_registered(db, &p.keys[1])?;
    library.move_to_trash(&[a])?;
    assert!(p.verify_registered(db, &p.keys[0]).is_err());
    assert_eq!(store.publish("Paper", &[b])?.added, 0);
    assert_eq!(store.load()?, catalog);
    Ok(())
}

#[test]
fn odt_project_registers_keys_locally_and_never_writes_the_source() -> Test {
    let dir = tempfile::tempdir()?;
    let (store, a, b) = fixture(dir.path())?;
    let path = dir.path().join("draft.OdT");
    fs::write(&path, b"original")?;
    assert!(
        store
            .enroll(
                "Mismatch",
                &path,
                ProjectFormat::Word,
                None,
                Syntax::Standard
            )
            .is_err()
    );
    let format = ProjectFormat::manuscript(&path).ok_or(LOCAL)?;
    let active = store.enroll("Paper", &path, format, None, Syntax::Standard)?;
    let project = active.active().ok_or(LOCAL)?;
    assert!(project.is_manuscript());
    assert_eq!(project.format.label(), "ODT");
    assert_eq!(serde_json::to_value(project)?["format"], "odt");
    let grouped = store.publish("Paper", &[a, b, a])?;
    let first = public_id(&store, a)?;
    let second = public_id(&store, b)?;
    assert_eq!(
        grouped.text,
        format!("[[cite:{first}--alpha; {second}--\u{5c71}\u{7530}2024]]")
    );
    assert_eq!(fs::read(&path)?, b"original");
    fs::write(&path, b"manuscript revision")?;
    let loaded = store.load()?;
    let project = loaded.active().ok_or(LOCAL)?;
    assert_eq!(project.ids, [a, b]);
    assert!(store.configure(project, Setting::Auto(true)).is_err());
    assert!(store.prepare(project, &Change::Refresh).is_err());
    assert_eq!(fs::read(&path)?, b"manuscript revision");
    let mut wrong = serde_json::to_value(loaded)?;
    wrong["projects"][0]["format"] = "word".into();
    assert!(
        serde_json::from_value::<Catalog>(wrong)?
            .validate()
            .is_err()
    );
    Ok(())
}

#[test]
fn manuscript_registration_distinguishes_unreadable_managed_and_unsupported_documents() {
    use super::super::word::opening_error;
    use crate::i18n::style_label as label;
    use reference_word_docx::Error;

    for (error, key) in [
        (Error::Foreign, "project-word-managed"),
        (Error::TooLarge, "project-document-large"),
        (Error::Unsupported, "project-document-unsupported"),
        (Error::Io, "project-word-path-error"),
        (Error::Invalid, "project-document-invalid"),
    ] {
        assert_eq!(opening_error(error), key);
        assert_ne!(label(key), key);
    }
}
