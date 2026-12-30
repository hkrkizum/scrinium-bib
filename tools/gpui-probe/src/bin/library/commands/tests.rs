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
