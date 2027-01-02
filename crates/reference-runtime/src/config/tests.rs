use super::*;
use std::io;

#[test]
fn imports_reject_unknown_versions_and_export_never_overwrites() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let file = tmp.path().join("preferences.toml");
    let mut prefs = Preferences::default();
    prefs.app.row_height = 39;
    prefs
        .library
        .searches
        .insert("secret".into(), "title:data".into());
    export(&file, &prefs)?;
    assert!(export(&file, &Preferences::default()).is_err());
    let copy = import(&file)?;
    assert_eq!(copy.app.row_height, 39);
    assert!(copy.library.searches.is_empty());
    std::fs::write(&file, "[app]\nconfig_version=99\n[library]")?;
    assert!(import(&file).is_err());
    std::fs::write(&file, "[app]\nrow_height=1\n[library]")?;
    assert!(import(&file).is_err());
    Ok(())
}

#[test]
fn distinct_library_names_do_not_share_profiles_and_invalid_files_are_preserved() -> io::Result<()>
{
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let second = tmp.path().join("other.sqlite3");
    let saved = tmp.path().join("library.toml");
    update_library(&db, |lib| {
        lib.searches
            .insert("research".into(), r#"NOT year:"""#.into());
        Ok(())
    })?;
    assert!(saved.exists());
    assert!(library(&second)?.searches.is_empty());
    update_library(&db, |lib| {
        lib.copy_format = "quarto".into();
        Ok(())
    })?;
    assert_eq!(library(&db)?.searches["research"], r#"NOT year:"""#);
    assert!(
        update_library(&db, |lib| {
            lib.copy_format = "???".into();
            Ok(())
        })
        .is_err()
    );
    assert_eq!(library(&db)?.copy_format, "quarto");
    let future = "config_version = 100\n";
    std::fs::write(&saved, future)?;
    assert!(update_library(&db, |_| Ok(())).is_err());
    assert_eq!(std::fs::read_to_string(saved)?, future);
    Ok(())
}

#[test]
fn latest_successful_opens_are_unique_and_bounded() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let mut state = State::default();
    for item in ["A", "B", "C", "B"] {
        state.remember(tmp.path().join(item), 2);
    }
    assert_eq!(
        state.recent,
        vec![tmp.path().join("B"), tmp.path().join("C")]
    );
    Ok(())
}

#[test]
fn preserve_legacy_settings_and_promote_them_to_portable_toml() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let original = "scrinium-list-v1 242 510\nyear 110 true\nkey 156 false\n";
    std::fs::write(tmp.path().join("library.sqlite3.list-settings"), original)?;
    std::fs::write(
        tmp.path().join("library.sqlite3.editor-settings"),
        "article-journal\ttrue\ttrue\t-affiliation\n",
    )?;
    migrate(&db)?;
    let cfg = library(&db)?;
    assert!(cfg.editor["article-journal"].collapsed);
    let list = cfg.list.ok_or(io::ErrorKind::NotFound)?;
    assert_eq!((list.left, list.right), (242, 510));
    assert_eq!(list.columns[0].name, "year");
    assert_eq!(list.columns[0].width, 110);
    assert_eq!(
        std::fs::read_to_string(tmp.path().join("library.sqlite3.list-settings"))?,
        original
    );
    Ok(())
}

#[test]
fn a_foreign_profile_path_cannot_disable_the_entire_restored_library() -> io::Result<()> {
    for path in [r"D:\My Library\PDF", "/home/researcher/PDF"] {
        let mut library = LibraryConfig::default();
        library.profiles.insert(
            "papers".into(),
            ImportProfile {
                source: "Lab".into(),
                format: "endnote".into(),
                root: path.into(),
            },
        );
        library.validate()?;
        let profile = library
            .profiles
            .get_mut("papers")
            .ok_or(io::ErrorKind::InvalidData)?;
        profile.root = "untrusted/relative".into();
        assert!(library.validate().is_err());
    }
    Ok(())
}

#[test]
fn invalid_library_structure_is_never_overwritten_or_published() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let file = library_path(&db);
    fs::write(
        &file,
        "[editor.book]\ncollapsed=false\nshow_empty=false\nfields=['-url','url']",
    )?;
    assert!(library(&db).is_err());
    assert!(update_library(&db, |_| Ok(())).is_err());
    assert!(fs::read_to_string(file)?.contains("-url"));
    let mut prefs = Preferences::default();
    prefs.app.backup.daily = 0;
    assert!(export(&dir.path().join("prefs.toml"), &prefs).is_err());
    assert!(!dir.path().join("prefs.toml").exists());
    Ok(())
}

#[test]
fn legacy_libraries_migrate_without_pinning_or_crossing_style_defaults() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let other = dir.path().join("other.sqlite3");
    fs::write(
        library_path(&db),
        "copy_format='at'\n[searches]\none='title:A'\n",
    )?;
    let before = library(&db)?;
    assert_eq!(
        before.style_id,
        "http://www.zotero.org/styles/nlm-citation-sequence"
    );
    assert!(before.style_revision.is_empty() && before.style_locale.is_empty());
    let revision = "ac".repeat(32);
    set_default_style(
        &db,
        "urn:local:journal",
        &revision,
        "zh-Hant-TW",
        "My journal",
    )?;
    let saved = library(&db)?;
    assert_eq!(saved.style_id, "urn:local:journal");
    assert_eq!(saved.style_title, "My journal");
    assert_eq!(saved.style_revision, revision);
    assert_eq!(saved.style_locale, "zh-Hant-TW");
    assert_eq!(saved.searches, before.searches);
    assert_eq!(saved.copy_format, before.copy_format);
    assert_eq!(library(&other)?.style_id, before.style_id);
    for (id, revision, locale) in [
        ("", "", ""),
        ("bad id", "", ""),
        ("urn:ok", "old", ""),
        ("urn:ok", "", "ja_XX"),
        ("urn:ok", "", "en--US"),
    ] {
        assert!(set_default_style(&db, id, revision, locale, "Title").is_err());
    }
    assert_eq!(library(&db)?, saved);
    Ok(())
}

#[test]
fn device_favorites_and_library_styles_survive_stale_settings_dialogs() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let config = root.join("config.toml");
    fs::write(&config, "font_size=19\n")?;
    let mut draft = Preferences {
        app: read(&config)?,
        ..Preferences::default()
    };
    let shown = draft.clone();
    assert!(draft.app.style_favorites.is_empty());
    for (id, selected) in [("A", true), ("B", true), ("B", true), ("A", false)] {
        favorite_in(root, id, selected)?;
    }
    let device: AppConfig = read(&config)?;
    assert_eq!(device.style_favorites, ["B"]);
    assert_eq!(device.font_size, 19);
    assert!(favorite_in(root, "bad\nid", true).is_err());
    set_default_style(&db, "B", "", "ja-JP", "Saved title")?;
    draft.app.font_size = 16;
    draft.library.copy_format = "quarto".into();
    let merged = save_in(root, &db, &shown, draft)?;
    assert_eq!(merged.app.style_favorites, ["B"]);
    assert_eq!(merged.app.font_size, 16);
    assert_eq!(merged.library.style_locale, "ja-JP");
    assert_eq!(merged.library.style_title, "Saved title");
    assert_eq!(merged.library.copy_format, "quarto");
    assert_eq!(read::<AppConfig>(&config)?, merged.app);
    assert_eq!(library(&db)?, merged.library);
    assert!(!fs::read_to_string(library_path(&db))?.contains("style_favorites"));
    let exchange = root.join("settings.toml");
    export(&exchange, &merged)?;
    let shared: Preferences = read(&exchange)?;
    assert!(shared.app.style_favorites.is_empty());
    assert_eq!(shared.library.style_id, LibraryConfig::default().style_id);
    assert!(shared.library.style_locale.is_empty());
    assert_eq!(shared.library.copy_format, "quarto");
    let future = "config_version = 91";
    fs::write(&config, future)?;
    assert!(favorite_in(root, "B", false).is_err());
    assert_eq!(fs::read_to_string(config)?, future);
    Ok(())
}

#[test]
fn style_history_is_unique_bounded_and_separate_from_library_history() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let state = root.join("state.toml");
    let db = root.join("library.sqlite3");
    let mut old = toml::Table::new();
    old.insert(
        "recent".into(),
        toml::Value::try_from([&db]).map_err(|_| invalid())?,
    );
    fs::write(&state, toml::to_string(&old).map_err(|_| invalid())?)?;
    for n in 0..12 {
        remember_style_in(root, &format!("s{n}"))?;
    }
    remember_style_in(root, "s5")?;
    let loaded: State = read(&state)?;
    assert_eq!(loaded.recent, [db]);
    assert_eq!(
        loaded.recent_styles,
        ["s5", "s11", "s10", "s9", "s8", "s7", "s6", "s4", "s3", "s2"]
    );
    assert!(!root.join("config.toml").exists());
    let future = "recent=[]\nunknown=true";
    fs::write(&state, future)?;
    assert!(remember_style_in(root, "test").is_err());
    assert_eq!(fs::read_to_string(state)?, future);
    Ok(())
}

#[test]
fn font_family_is_device_only_and_round_trips_without_changing_legacy_defaults() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let draft = tmp.path().join("preferences.toml");
    let exported = tmp.path().join("export.toml");
    fs::write(&draft, "[app]\nfont_size = 16\n[library]\n")?;
    let old = import(&draft)?;
    assert_eq!(old.app.font_size, 16);
    assert!(
        !toml::to_string(&old)
            .map_err(io::Error::other)?
            .contains("font_family")
    );
    let family = "\u{6e38}\u{30b4}\u{30b7}\u{30c3}\u{30af} UI";
    fs::write(
        &draft,
        format!("[app]\nfont_family = '{family}'\n[library]\n"),
    )?;
    let prefs = import(&draft)?;
    export(&exported, &prefs)?;
    assert_eq!(import(&exported)?, prefs);
    assert!(fs::read_to_string(&exported)?.contains(family));
    assert!(
        !toml::to_string(&prefs.library)
            .map_err(io::Error::other)?
            .contains(family)
    );
    for invalid in ["    ", "a\\nb", &"x".repeat(257)] {
        fs::write(
            &draft,
            format!("[app]\nfont_family = \"{invalid}\"\n[library]\n"),
        )?;
        assert!(import(&draft).is_err());
    }
    Ok(())
}

#[test]
fn window_preferences_release_saved_sets_without_removing_them_on_disk() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    update_library(&db, |settings| {
        settings.views.insert("Reading".into(), test_view());
        settings.papers.insert("Draft".into(), sample_paper());
        settings.style_title = "Original".into();
        settings.copy_format = "at".into();
        Ok(())
    })?;
    let mut prefs = Preferences {
        library: library(&db)?.for_window(),
        ..Default::default()
    };
    assert!(prefs.library.views.is_empty());
    assert!(prefs.library.papers.is_empty());
    assert_eq!(prefs.library.style_title, "Original");
    assert_eq!(prefs.library.copy_format, "at");
    let shown = prefs.clone();
    prefs.library.copy_format = "quarto".into();
    update_library(&db, |settings| {
        settings.papers.insert("New".into(), sample_paper());
        Ok(())
    })?;
    save_in(dir.path(), &db, &shown, prefs)?;
    let fresh = library(&db)?;
    assert_eq!(fresh.papers.len(), 2);
    assert_eq!(fresh.views.len(), 1);
    assert_eq!(fresh.copy_format, "quarto");
    Ok(())
}

#[test]
fn new_writing_data_keeps_the_legacy_file_and_survives_every_snapshot()
-> Result<(), Box<dyn std::error::Error>> {
    use reference_storage::SqliteStore;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let store = SqliteStore::open(&db)?;
    let path = library_path(&db);
    let original = "# Keep this comment\ncopy_format = 'quarto'\n[searches]\nTrial = 'year:2020'\n";
    fs::write(&path, original)?;
    let legacy = library(&db)?;
    assert!(legacy.views.is_empty() && legacy.papers.is_empty());
    let old_toml = toml::to_string(&legacy)?;
    assert!(!old_toml.contains("[views") && !old_toml.contains("[papers"));
    let name = "Study";
    update_library(&db, |settings| {
        settings.views.insert(name.into(), test_view());
        Ok(())
    })?;
    let previous = dir.path().join("library.toml.before-writing");
    assert_eq!(fs::read_to_string(&previous)?, original);
    update_library(&db, |settings| {
        settings.papers.insert(name.into(), sample_paper());
        Ok(())
    })?;
    assert_eq!(fs::read_to_string(&previous)?, original);
    let expected = library(&db)?;
    assert_eq!(expected.searches, legacy.searches);
    assert_eq!(expected.papers.len(), 1);
    assert_eq!(expected.views.len(), 1);
    let mut prefs = Preferences {
        library: expected.clone(),
        ..Default::default()
    };
    let destination = dir.path().join("prefs-export.toml");
    export(&destination, &prefs)?;
    assert!(import(&destination)?.library.papers.is_empty());
    assert!(import(&destination)?.library.views.is_empty());
    prefs.library = legacy;
    assert_eq!(
        save_in(dir.path(), &db, &prefs, prefs.clone())?.library,
        expected
    );
    for mode in ["full", "auto"] {
        let backup = dir.path().join(mode);
        if mode == "auto" {
            store.automatic_backup(&backup)?;
        } else {
            store.full_backup(&backup, false, |_, _| {})?;
        }
        let restored = dir.path().join(format!("restore-{mode}"));
        SqliteStore::restore_snapshot(&backup, &restored, &Default::default())?;
        assert_eq!(library(&restored.join("library.sqlite3"))?, expected);
    }
    Ok(())
}

#[test]
fn writing_migration_does_not_replace_a_previous_copy_or_commit_invalid_records() -> io::Result<()>
{
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("other.sqlite3");
    let path = library_path(&db);
    let copy = dir.path().join("other.sqlite3.library.toml.before-writing");
    fs::write(&path, "config_version = 1")?;
    fs::write(&copy, "Do not overwrite")?;
    assert!(
        update_library(&db, |settings| {
            settings.papers.insert(" ".into(), sample_paper());
            Ok(())
        })
        .is_err()
    );
    assert_eq!(fs::read_to_string(&path)?, "config_version = 1");
    update_library(&db, |settings| {
        settings.papers.insert("Paper".into(), sample_paper());
        Ok(())
    })?;
    assert_eq!(fs::read_to_string(copy)?, "Do not overwrite");
    assert_eq!(
        fs::read_to_string(
            dir.path()
                .join("other.sqlite3.library.toml.before-writing.1")
        )?,
        "config_version = 1"
    );
    Ok(())
}

#[test]
fn another_process_holding_the_library_lock_blocks_both_saves() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let app = tmp.path().join("app");
    let marker = fs::File::create(tmp.path().join("library.toml.lock"))?;
    marker.try_lock()?;
    for failure in [
        update_library(&db, |_| Ok(())),
        save_in(&app, &db, &Preferences::default(), Preferences::default()).map(|_| ()),
    ] {
        assert_eq!(
            failure.err().map(|error| error.kind()),
            Some(io::ErrorKind::WouldBlock)
        );
    }
    assert!(!library_path(&db).exists());
    assert!(!app.exists());
    drop(marker);
    update_library(&db, |settings| {
        settings.searches.insert("new".into(), "title:test".into());
        Ok(())
    })?;
    save_in(&app, &db, &Preferences::default(), Preferences::default())?;
    assert_eq!(library(&db)?.searches["new"], "title:test");
    Ok(())
}

#[test]
fn new_sort_preferences_preserve_legacy_settings_and_unknown_orders_are_rejected() -> io::Result<()>
{
    use reference_application::{SearchSort, SortColumn, SortDirection};
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let path = dir.path().join("config.toml");
    let old = "# Original\ndefault_sort = 'year'\n";
    fs::write(&path, old)?;
    let mut prefs = Preferences::default();
    prefs.app.default_sort = "column_lead_ascending".into();
    save_in(
        dir.path(),
        &db,
        &settings_in(dir.path(), &db)?,
        prefs.clone(),
    )?;
    assert_eq!(
        read::<AppConfig>(&path)?.sort(),
        SearchSort::Column(SortColumn::Lead, SortDirection::Ascending)
    );
    assert_eq!(
        fs::read_to_string(dir.path().join("config.toml.before-column-sort"))?,
        old
    );
    prefs.app.default_sort = "column_fake_descending".into();
    assert!(save_in(dir.path(), &db, &settings_in(dir.path(), &db)?, prefs).is_err());
    Ok(())
}

#[test]
fn identity_maps_are_validated_and_preserved_across_settings_changes() -> io::Result<()> {
    let mut cfg = LibraryConfig::default();
    let id = "b".repeat(32);
    cfg.search_ids.insert("A".into(), id.clone());
    assert!(cfg.validate().is_err());
    cfg.searches.insert("A".into(), "year:2021".into());
    cfg.views.insert("A".into(), test_view());
    cfg.view_ids.insert("A".into(), id);
    assert!(cfg.validate().is_err());
    cfg.view_ids.insert("A".into(), "bad".into());
    assert!(cfg.validate().is_err());
    cfg.view_ids.insert("A".into(), "a".repeat(32));
    cfg.validate()?;
    let mut current = LibraryConfig::default();
    current.inherit_data(cfg.clone());
    assert_eq!(current.search_ids, cfg.search_ids);
    assert_eq!(current.view_ids, cfg.view_ids);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    let old = "config_version = 1\n[searches]\nA = 'year:2021'\n";
    fs::write(library_path(&path), old)?;
    assert!(library(&path)?.search_ids.is_empty());
    update_library(&path, |stored| {
        stored.search_ids = cfg.search_ids;
        Ok(())
    })?;
    assert_eq!(
        fs::read_to_string(dir.path().join("library.toml.before-source-ids"))?,
        old
    );
    Ok(())
}

#[test]
fn window_does_not_hold_private_lists_or_bulk_presets_between_dialogs() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    update_library(&db, |cfg| {
        cfg.searches
            .insert("Large".into(), format!("title:{}", "a".repeat(3980)));
        cfg.profiles.insert(
            "Import".into(),
            ImportProfile {
                format: "ris".into(),
                source: "Study".into(),
                root: PathBuf::new(),
            },
        );
        cfg.duplicate_exclusions.insert("a".repeat(64));
        cfg.list = Some(SavedList::default());
        cfg.editor.insert(
            "book".into(),
            SavedEditor {
                collapsed: true,
                show_empty: false,
                fields: vec!["url".into()],
            },
        );
        cfg.style_title = "Default".into();
        Ok(())
    })?;
    let before = library(&db)?;
    let resident = before.clone().for_window();
    assert!(resident.searches.is_empty());
    assert!(resident.profiles.is_empty());
    assert!(resident.duplicate_exclusions.is_empty());
    assert!(resident.editor.is_empty());
    assert!(resident.list.is_none());
    assert_eq!(resident.style_title, before.style_title);
    save_in(
        dir.path(),
        &db,
        &settings_in(dir.path(), &db)?,
        Preferences {
            app: AppConfig::default(),
            library: resident,
        },
    )?;
    assert_eq!(library(&db)?, before);
    Ok(())
}

#[test]
fn another_instance_cannot_update_favorites_or_settings_under_the_device_lock() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let marker = fs::File::create(root.join("config.toml.lock"))?;
    marker.try_lock()?;
    let draft = Preferences::default();
    for outcome in [
        favorite_in(root, "A", true),
        save_in(root, &db, &draft, draft.clone()).map(drop),
    ] {
        assert_eq!(
            outcome.err().map(|err| err.kind()),
            Some(io::ErrorKind::WouldBlock)
        );
    }
    assert!(!root.join("config.toml").exists());
    assert!(!library_path(&db).exists());
    drop(marker);
    favorite_in(root, "A", true)?;
    let saved = save_in(root, &db, &draft, draft.clone())?;
    assert_eq!(saved.app.style_favorites, ["A"]);
    Ok(())
}

#[test]
fn stale_device_or_library_policy_is_rejected_before_either_file_changes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let app_file = root.join("config.toml");
    let portable = library_path(&db);
    let first = Preferences::default();
    let mut modified = first.clone();
    modified.app.backup.daily = 21;
    let second = save_in(root, &db, &first, modified)?;
    let mut stale = first.clone();
    stale.app.font_size = 18;
    let before = (fs::read(&app_file)?, fs::read(&portable)?);
    assert_eq!(
        save_in(root, &db, &first, stale)
            .err()
            .map(|err| err.kind()),
        Some(io::ErrorKind::AlreadyExists)
    );
    assert_eq!(before, (fs::read(&app_file)?, fs::read(&portable)?));
    update_library(&db, |cfg| {
        cfg.external_pdf = true;
        Ok(())
    })?;
    let mut draft = second.clone();
    draft.app.font_size = 19;
    let before = (fs::read(&app_file)?, fs::read(&portable)?);
    assert_eq!(
        save_in(root, &db, &second, draft)
            .err()
            .map(|err| err.kind()),
        Some(io::ErrorKind::AlreadyExists)
    );
    assert_eq!(before, (fs::read(&app_file)?, fs::read(&portable)?));
    let fresh = settings_in(root, &db)?;
    let mut edited = fresh.clone();
    edited.app.font_size = 19;
    let saved = save_in(root, &db, &fresh, edited)?;
    assert!(saved.library.external_pdf);
    assert_eq!(saved.app.backup.daily, 21);
    assert_eq!(saved.app.font_size, 19);
    Ok(())
}

#[test]
fn theme_is_device_scoped_and_light_preserves_legacy_settings() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let path = root.join("config.toml");
    let old = "# Legacy\nfont_size = 15\n";
    fs::write(&path, old)?;
    let shown = settings_in(root, &db)?;
    assert_eq!(shown.app.theme, Mode::Light);
    let mut draft = shown.clone();
    draft.app.theme = Mode::Dark;
    let dark = save_in(root, &db, &shown, draft)?;
    assert_eq!(app_in(root)?.theme, Mode::Dark);
    assert_eq!(
        fs::read_to_string(root.join("config.toml.before-theme"))?,
        old
    );
    assert!(!fs::read_to_string(library_path(&db))?.contains("theme"));
    let transfer = root.join("preferences.toml");
    export(&transfer, &dark)?;
    assert_eq!(import(&transfer)?.app.theme, Mode::Dark);
    save_in(root, &db, &dark, shown)?;
    assert!(!fs::read_to_string(&path)?.contains("theme"));
    fs::write(&path, "theme = 'unknown'\n")?;
    assert!(app_in(root).is_err());
    Ok(())
}

#[test]
fn multi_sort_restores_startup_priority_and_protects_the_last_single_rule() -> io::Result<()> {
    use reference_application::{SearchSort, SortColumn::*, SortDirection::*};
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let old = "# Original\ndefault_sort = 'column_year_descending'\n";
    fs::write(root.join("config.toml"), old)?;
    let shown = settings_in(root, &db)?;
    let mut next = shown.clone();
    let encoded = "column_year_descending,column_lead_ascending,column_pmid_descending";
    let expected =
        SearchSort::from_rules(&[(Year, Descending), (Lead, Ascending), (Pmid, Descending)])
            .ok_or_else(invalid)?;
    assert_eq!(order::startup(encoded), Some(expected));
    assert_eq!(order::code(expected), encoded);
    next.app.default_sort = encoded.into();
    let saved = save_in(root, &db, &shown, next)?;
    assert_eq!(app_in(root)?.sort(), expected);
    assert_eq!(
        fs::read_to_string(root.join("config.toml.before-multi-sort"))?,
        old
    );
    let path = root.join("preferences.toml");
    export(&path, &saved)?;
    assert_eq!(import(&path)?.app.sort(), expected);
    for malformed in [
        "column_title_ascending,column_title_descending",
        "year,column_lead_descending",
        "registration,column_year_ascending",
        "column_year_ascending,",
        ",column_year_ascending",
        "column_year_ascending,column_unknown_descending",
    ] {
        assert_eq!(order::startup(malformed), None);
    }
    Ok(())
}

#[test]
fn interface_language_is_device_scoped_and_missing_means_japanese() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let path = root.join("config.toml");
    let old = "# Legacy\nfont_size = 15\n";
    fs::write(&path, old)?;
    let shown = settings_in(root, &db)?;
    assert_eq!(shown.app.language, Language::Ja);
    let mut draft = shown.clone();
    draft.app.language = Language::En;
    let english = save_in(root, &db, &shown, draft)?;
    assert_eq!(app_in(root)?.language, Language::En);
    assert_eq!(
        fs::read_to_string(root.join("config.toml.before-language"))?,
        old
    );
    assert!(!fs::read_to_string(library_path(&db))?.contains("language"));
    let transfer = root.join("preferences.toml");
    export(&transfer, &english)?;
    assert_eq!(import(&transfer)?.app.language, Language::En);
    save_in(root, &db, &english, shown)?;
    assert!(!fs::read_to_string(&path)?.contains("language"));
    fs::write(&path, "language = 'unknown'\n")?;
    assert!(app_in(root).is_err());
    Ok(())
}

#[test]
fn list_schema_checks_are_available_without_a_window() -> io::Result<()> {
    let mut list = SavedList::default();
    list.columns.retain(|col| col.name == "title");
    list.columns[0].visible = false;
    list.columns[0].width = 0;
    let resolved = list.resolved_columns().ok_or(io::ErrorKind::InvalidData)?;
    assert_eq!(resolved.len(), Column::defaults().len());
    assert_eq!(resolved[0].name, "title");
    assert!(resolved[0].visible);
    assert_eq!(resolved[0].width, Column::MIN_WIDTH);
    list.columns.push(list.columns[0].clone());
    assert!(list.resolved_columns().is_none());
    list.columns[1].name = "unknown".into();
    assert!(list.resolved_columns().is_none());
    Ok(())
}

#[test]
fn interrupted_settings_preserve_original_text_or_the_completed_pair() -> io::Result<()> {
    for completed in [false, true] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let db = root.join("library.sqlite3");
        let app = root.join("config.toml");
        let library = library_path(&db);
        let original = "# User formatting\nrow_height = 31\n";
        fs::write(&app, original)?;
        let mut next = settings_in(root, &db)?;
        next.app.row_height = 37;
        next.library.copy_format = "quarto".into();
        let staged = stage(&app, &next.app)?;
        let scoped = stage(&library, &next.library)?;
        {
            let _lock = lock_settings(&library)?;
            let _app = lock_settings(&app)?;
            SettingsJournal::prepare(root, &library, &staged, &scoped)?;
            staged.persist(&app)?;
            if completed {
                scoped.persist(&library)?;
            }
            assert!(app_in(root).is_err());
        }
        let recovered = settings_in(root, &db)?;
        if completed {
            assert_eq!(recovered.app.row_height, 37);
            assert_eq!(recovered.library.copy_format, "quarto");
        } else {
            assert_eq!(fs::read_to_string(&app)?, original);
            assert_eq!(recovered.app.row_height, 31);
            assert!(!library.exists());
        }
        assert!(!root.join(PENDING).exists());
        assert_eq!(app_in(root)?, recovered.app);
    }
    Ok(())
}

#[test]
fn interrupted_settings_never_overwrite_unrelated_edits() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let db = root.join("library.sqlite3");
    let app = root.join("config.toml");
    let library = library_path(&db);
    let staged = stage(&app, &AppConfig::default())?;
    let scoped = stage(&library, &LibraryConfig::default())?;
    drop(lock_settings(&library)?);
    SettingsJournal::prepare(root, &library, &staged, &scoped)?;
    staged.persist(&app)?;
    fs::write(&library, "# Changed independently\n")?;
    assert!(app_in(root).is_err());
    assert!(root.join(PENDING).exists());
    assert!(app.exists());
    assert_eq!(fs::read_to_string(&library)?, "# Changed independently\n");
    fs::remove_file(&library)?;
    assert_eq!(app_in(root)?, AppConfig::default());
    assert!(!app.exists());
    assert!(!root.join(PENDING).exists());
    Ok(())
}

#[test]
fn process_exit_during_settings_save_recovers_only_the_reviewed_pair() -> io::Result<()> {
    use crate::interruption;

    if interruption::child() {
        let root = std::env::current_dir()?;
        let db = root.join("library.sqlite3");
        let shown = settings_in(&root, &db)?;
        let mut next = shown.clone();
        next.app.row_height = 37;
        next.library.copy_format = "quarto".into();
        save_in(&root, &db, &shown, next)?;
        return Err(io::Error::other("settings save finished"));
    }
    for (site, changed) in [("app", false), ("library", false), ("app", true)] {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let db = root.join("library.sqlite3");
        let app = root.join("config.toml");
        let scoped = library_path(&db);
        let original = "# User formatting\nrow_height = 31\n";
        let portable = "# Local formatting\ncopy_format = 'at'\n";
        fs::write(&app, original)?;
        fs::write(&scoped, portable)?;
        let shown = settings_in(root, &db)?;
        interruption::interrupt(root, site)?;
        assert!(root.join(PENDING).exists());
        assert_eq!(read::<AppConfig>(&app)?.row_height, 37);
        if changed {
            let external = "# Independent save\ncopy_format = 'at'\n";
            fs::write(&scoped, external)?;
            assert!(settings_in(root, &db).is_err());
            assert_eq!(fs::read_to_string(&scoped)?, external);
            assert_eq!(read::<AppConfig>(&app)?.row_height, 37);
            assert!(root.join(PENDING).exists());
            fs::write(&scoped, portable)?;
        }
        let recovered = settings_in(root, &db)?;
        if site == "library" {
            assert_eq!(recovered.app.row_height, 37);
            assert_eq!(recovered.library.copy_format, "quarto");
            assert_eq!(
                save_in(root, &db, &shown, shown.clone())
                    .err()
                    .map(|e| e.kind()),
                Some(io::ErrorKind::AlreadyExists)
            );
        } else {
            assert_eq!(fs::read_to_string(&app)?, original);
            assert_eq!(fs::read_to_string(&scoped)?, portable);
        }
        assert!(!root.join(PENDING).exists());
        assert_eq!(settings_in(root, &db)?, recovered);
    }
    Ok(())
}

#[test]
fn resizing_leaves_output_subscribers_idle_but_a_mixed_write_wakes_them() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let sub = changes::subscribe(&db);
    for width in [245, 246] {
        update_library(&db, |cfg| {
            cfg.list.get_or_insert_with(SavedList::default).left = width;
            Ok(())
        })?;
        assert!(sub.events.is_empty());
    }
    update_library(&db, |cfg| {
        cfg.list = None;
        cfg.searches.insert("Tracked".into(), "year:2025".into());
        Ok(())
    })?;
    assert!(sub.take().all);
    Ok(())
}

#[test]
fn queued_geometry_drains_in_order_and_never_reverts_label_order() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let sub = changes::subscribe(&db);
    let (mut writer, failures) = layout::Writer::start(&db)?;
    for left in 220..320 {
        writer.submit(SavedList {
            left,
            ..Default::default()
        })?;
    }
    writer.flush()?;
    let saved = library(&db)?.list.ok_or_else(invalid)?;
    assert_eq!(saved.left, 319);
    layout::reorder(&db, &saved, layout::LabelKind::Tag, vec![3, 1])?;
    assert!(layout::reorder(&db, &saved, layout::LabelKind::Tag, vec![1, 3]).is_err());
    writer.submit(SavedList { left: 320, ..saved })?;
    drop(writer);
    let latest = library(&db)?.list.ok_or_else(invalid)?;
    assert_eq!(latest.left, 320);
    assert_eq!(latest.tag_order, [3, 1]);
    assert!(failures.is_empty() && sub.events.is_empty());
    Ok(())
}

#[test]
fn queued_layout_failures_reach_the_subscriber_and_the_barrier() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let (mut writer, failures) = layout::Writer::start(&db)?;
    fs::write(library_path(&db), "not a table")?;
    writer.submit(SavedList::default())?;
    assert!(writer.flush().is_err());
    assert!(failures.try_recv().is_ok());
    assert_eq!(fs::read_to_string(library_path(&db))?, "not a table");
    Ok(())
}
