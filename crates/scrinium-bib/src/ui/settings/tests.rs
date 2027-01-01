//! Settings edits are staged until the dialog is explicitly saved.

use super::draft::{self, Field, Page};
use crate::config::Preferences;
use std::{collections::BTreeSet, path::PathBuf};

#[test]
fn navigation_and_search_hints_resolve_in_both_languages() {
    for key in [
        "prefs-pages",
        "prefs-tools",
        "prefs-discovery",
        "prefs-discovery-tip",
        "similar-open",
        "similar-open-tip",
    ] {
        let [ja, en] = crate::i18n::translations(key);
        assert_ne!(ja, en, "{key}");
        for caption in [ja, en] {
            assert_ne!(caption, key);
            assert!(!caption.trim().is_empty());
        }
    }
}

#[test]
fn every_default_field_can_be_submitted_unchanged() -> Result<(), draft::Issue> {
    let prefs = Preferences::default();
    let values = draft::values(&prefs);
    let keys = values
        .iter()
        .map(|(field, _)| field)
        .collect::<BTreeSet<_>>();
    assert_eq!(keys.len(), values.len());
    assert_eq!(draft::apply(&prefs, values)?, prefs);
    Ok(())
}

#[test]
fn invalid_values_report_their_page_without_updating_the_original() {
    let prefs = Preferences::default();
    for (field, text, page) in [
        (Field::Root, "", Page::General),
        (Field::Root, "relative/path", Page::General),
        (Field::Recent, "51", Page::General),
        (Field::Backup, "../backups", Page::Backup),
        (Field::Idle, "0", Page::Backup),
        (Field::Daily, "91", Page::Backup),
        (Field::Weekly, "53", Page::Backup),
        (Field::Monthly, "-1", Page::Backup),
        (Field::Bulk, "1000001", Page::Backup),
        (Field::Days, "0", Page::Alerts),
        (Field::Count, "1024.5", Page::Alerts),
        (Field::Size, "1000001", Page::Alerts),
        (Field::Delay, "3601", Page::Alerts),
        (Field::Key, "{original}", Page::Files),
        (Field::Pdf, "../{key}", Page::Files),
        (Field::Font, "11", Page::Display),
        (Field::Row, "57", Page::Display),
    ] {
        let result = draft::apply(&prefs, [(Field::Font, "19".into()), (field, text.into())]);
        assert_eq!(
            result.err().map(|issue| issue.page),
            Some(page),
            "{field:?}"
        );
    }
    assert_eq!(prefs, Preferences::default());
}

#[test]
fn optional_directory_zero_retention_and_patterns_round_trip()
-> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::current_dir()?.join("new path");
    let mut initial = Preferences::default();
    initial.app.backup.directory = path.clone();
    let updated = draft::apply(
        &initial,
        [
            (Field::Root, path.to_string_lossy().into_owned()),
            (Field::Backup, "".into()),
            (Field::Weekly, "0".into()),
            (Field::Monthly, "0".into()),
            (Field::Delay, "0".into()),
            (Field::Key, "{author}-{year}".into()),
            (Field::Pdf, "{key}-{titleword}".into()),
        ],
    )
    .map_err(|_| "valid preferences rejected")?;
    assert_eq!(initial.app.backup.directory, path);
    assert_eq!(updated.app.default_directory, path);
    assert_eq!(updated.app.backup.directory, PathBuf::new());
    assert_eq!(updated.app.backup.weekly, 0);
    assert_eq!(updated.app.backup.monthly, 0);
    assert_eq!(updated.app.import_threshold_seconds, 0);
    assert_eq!(updated.library.key_template, "{author}-{year}");
    assert_eq!(updated.library.pdf_template, "{key}-{titleword}");
    Ok(())
}

#[test]
fn reset_or_import_never_replaces_saved_searches_or_import_profiles() {
    let mut active = Preferences::default();
    active.app.font_size = 20;
    active
        .library
        .searches
        .insert("a".into(), "year:2001".into());
    active
        .library
        .profiles
        .insert("raw".into(), Default::default());
    let mut imported = Preferences::default();
    imported
        .library
        .searches
        .insert("b".into(), "year:2010".into());
    for replacement in [Preferences::default(), imported] {
        let result = draft::replace(&active, replacement);
        assert_eq!(result.library.searches, active.library.searches);
        assert_eq!(result.library.profiles, active.library.profiles);
        assert_eq!(result.app.font_size, Preferences::default().app.font_size);
    }
}

#[test]
fn previews_follow_the_edited_key_without_exposing_library_data() {
    assert_eq!(
        draft::preview("{author}{year}", "{key} - {titleword}"),
        Some(("Smith2024".into(), "Smith2024 - Memory.pdf".into()))
    );
    assert!(draft::preview("{bad}", "{key}").is_none());
    assert!(draft::preview("{title}", "../{original}").is_none());
}

#[test]
fn output_styles_open_separately_from_the_draft_pages() {
    let key = "prefs-styles";
    assert_ne!(crate::ui::label(key), key);
    assert!(!super::PAGES.iter().any(|page| page.1 == key));
}

#[test]
fn unavailable_fonts_preview_the_default_and_survive_unrelated_settings_edits()
-> Result<(), draft::Issue> {
    use super::controls::font_choices;
    use crate::ui::fonts::{DEFAULT_FAMILY, resolve};
    use gpui_kit::component::select::SelectItem as _;

    let mut prefs = Preferences::default();
    prefs.app.font_family = "Old UI".into();
    let installed = vec!["Book Sans".to_string()];
    let options = font_choices(&installed, &prefs.app.font_family);
    assert_eq!(options[0].value(), "");
    assert!(options.iter().any(|o| o.value() == "Old UI"));
    assert!(options.iter().any(|o| o.matches("book sa")));
    assert_eq!(resolve("Book Sans", &installed), "Book Sans");
    assert_eq!(resolve("Old UI", &installed), DEFAULT_FAMILY);
    assert_eq!(resolve("", &installed), DEFAULT_FAMILY);
    let changed = draft::apply(&prefs, [(Field::Font, "17".into())])?;
    assert_eq!(changed.app.font_family, "Old UI");
    let reset = draft::replace(&changed, Preferences::default());
    assert!(reset.app.font_family.is_empty());
    assert_eq!(prefs.app.font_family, "Old UI");
    assert_eq!(font_choices(&installed, "Book Sans").len(), 2);
    Ok(())
}
