use super::search::CommandSearch as _;
use super::*;
use std::collections::HashSet;

#[test]
fn defaults_cover_the_existing_shortcuts_and_the_new_palette() {
    let keys = Keymap::default();
    assert_eq!(keys.validate(), Ok(()));
    let mut distinct = HashSet::new();
    for &action in ALL {
        assert!(distinct.insert(action));
        assert_ne!(label(action.text()), action.text());
    }
    assert_eq!(
        keys.resolve("", "Ctrl+Shift+P", true),
        Hit::Run(Action::Palette)
    );
    assert_eq!(keys.resolve("", "Ctrl+K", true), Hit::Prefix);
    assert_eq!(
        keys.resolve("Ctrl+K", "Ctrl+S", true),
        Hit::Run(Action::Help)
    );
    assert_eq!(keys.resolve("Ctrl+K", "F1", true), Hit::None);
    assert_eq!(
        keys.resolve("", "Ctrl+Shift+N", true),
        Hit::Run(Action::Project)
    );
    assert_eq!(keys.resolve("", "Ctrl+S", true), Hit::Run(Action::Save));
}

#[test]
fn maps_round_trip_and_refuse_collisions_in_either_order() -> Result<(), Box<dyn std::error::Error>>
{
    let mut keys = Keymap::default();
    assert_eq!(
        keys.assign(Action::Import, "Ctrl+F"),
        Err(Issue::Conflict(Action::Find))
    );
    assert_eq!(
        keys.assign(Action::Palette, "Ctrl+K"),
        Err(Issue::NeedsSecondKey)
    );
    assert_eq!(
        keys.assign(Action::Settings, "Ctrl+S Ctrl+A"),
        Err(Issue::Conflict(Action::Save))
    );
    assert_eq!(keys.assign(Action::Import, "Ctrl+K I"), Ok(()));
    assert_eq!(keys.assign(Action::Find, ""), Ok(()));
    assert_eq!(keys.assign(Action::Settings, "Ctrl+F"), Ok(()));
    assert_eq!(keys.resolve("", "Ctrl+F", true), Hit::Run(Action::Settings));
    assert_eq!(keys.resolve("Ctrl+K", "I", true), Hit::Run(Action::Import));
    assert_eq!(
        keys.resolve("Ctrl+K", "Ctrl+S", true),
        Hit::Run(Action::Help)
    );
    let round: Keymap = toml::from_str(&toml::to_string(&keys)?)?;
    assert_eq!(round, keys);
    assert_eq!(keys.assign(Action::Settings, ""), Ok(()));
    assert_eq!(
        keys.assign(Action::Find, Action::Find.default_key()),
        Ok(())
    );
    assert_eq!(keys.resolve("", "Ctrl+F", true), Hit::Run(Action::Find));
    Ok(())
}

#[test]
fn invalid_keys_cannot_intercept_text_or_native_editing() {
    for chord in [
        "K",
        "Ctrl+C",
        "Ctrl+V",
        "Ctrl+X",
        "Ctrl+A",
        "Ctrl+Z",
        "Ctrl+Y",
        "Ctrl+K Escape",
        "Ctrl+K Ctrl+J K",
        "Ctrl+Ctrl+K",
        "Ctrl+",
        " ",
        "F0",
        "F13",
        "Ctrl+K  Ctrl+S",
        "Alt+F4",
        "Shift+S",
        "P",
    ] {
        assert_eq!(
            Keymap::default().assign(Action::Settings, chord),
            Err(Issue::Invalid),
            "{chord}"
        );
    }
}

#[test]
fn filtering_finds_japanese_english_shortcuts_and_no_results() {
    let keys = Keymap::default();
    assert!(
        keys.filter(label("detailed-search"))
            .contains(&Action::Advanced)
    );
    assert!(keys.filter("pRoJect new").contains(&Action::Project));
    assert!(keys.filter("ctrl+k ctrl+s").contains(&Action::Help));
    assert!(keys.filter("zzzunknown").is_empty());
}

#[test]
fn list_only_prefix_does_not_consume_typing_outside_the_list() {
    let mut keys = Keymap::default();
    assert_eq!(keys.assign(Action::Files, "Ctrl+E Z"), Ok(()));
    assert_eq!(keys.resolve("", "Ctrl+E", false), Hit::None);
    assert_eq!(keys.resolve("", "Ctrl+E", true), Hit::Prefix);
    assert_eq!(keys.resolve("Ctrl+E", "Z", false), Hit::None);
    assert_eq!(keys.resolve("Ctrl+E", "Z", true), Hit::Run(Action::Files));
    assert_eq!(keys.assign(Action::Settings, "Ctrl+E S"), Ok(()));
    assert_eq!(keys.resolve("", "Ctrl+E", false), Hit::Prefix);
    assert_eq!(
        keys.resolve("Ctrl+E", "S", false),
        Hit::Run(Action::Settings)
    );
}

#[test]
fn palette_matches_project_phrases_initials_and_skipped_characters() {
    let keys = Keymap::default();
    for query in [
        "create new pro",
        "create new pro...",
        "CNP",
        "nwprj",
        "nEw prj",
        "project new",
        "crte \u{3000}prj",
        "\u{ff23}\u{ff2e}\u{ff30}",
        "\u{65b0}\u{898f}\u{30d7}\u{30ed}\u{30b8}\u{30a7}\u{30af}\u{30c8}\u{306e}\u{4f5c}\u{6210}",
        "\u{65b0}\u{30d7}\u{4f5c}",
        "\u{65b0}\u{898f} prj",
    ] {
        assert_eq!(
            keys.filter(query).first(),
            Some(&Action::Project),
            "{query}"
        );
    }
}

#[test]
fn palette_prioritizes_labels_and_respects_updated_chords() {
    let mut keys = Keymap::default();
    for (query, action) in [
        ("settings", Action::Settings),
        ("edit shortcuts", Action::Bindings),
        ("cmdplt", Action::Palette),
        ("subm chk", Action::Preflight),
        ("bkprstr", Action::Backup),
        ("remap", Action::Bindings),
        ("search find focus", Action::Find),
        ("Ctrl+Shift+N", Action::Project),
    ] {
        assert_eq!(keys.filter(query).first(), Some(&action), "{query}");
    }
    assert_eq!(keys.assign(Action::Import, "Ctrl+K I"), Ok(()));
    assert_eq!(keys.filter("ctrl+k i").first(), Some(&Action::Import));
    assert_eq!(keys.assign(Action::Import, ""), Ok(()));
    assert!(!keys.filter("ctrl+k i").contains(&Action::Import));
}

#[test]
fn palette_keeps_default_order_and_requires_each_token() {
    let keys = Keymap::default();
    assert_eq!(keys.filter("  \t "), ALL);
    assert!(keys.filter("create new pro zzq").is_empty());
    assert!(keys.filter("prj new").contains(&Action::Project));
    assert!(!keys.filter("prjwne").contains(&Action::Project));
    let results = keys.filter("proj");
    assert_eq!(results.len(), results.iter().collect::<HashSet<_>>().len());
    assert_eq!(results, keys.filter("proj"));
}

#[test]
fn every_command_can_be_found_by_either_complete_caption() {
    let keys = Keymap::default();
    for &action in ALL {
        for title in crate::i18n::translations(action.text()) {
            assert_ne!(title, action.text());
            assert_eq!(keys.filter(title).first(), Some(&action), "{title}");
        }
    }
}

#[test]
fn compact_titles_beat_incidental_matches_in_longer_actions() {
    let keys = Keymap::default();
    for query in ["project", "prj", "project new", "crte prj"] {
        assert_eq!(
            keys.filter(query).first(),
            Some(&Action::Project),
            "{query}"
        );
    }
    assert!(keys.filter("...").is_empty());
}
