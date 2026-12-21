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
