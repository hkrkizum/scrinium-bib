//! UI acceptance: the files action stays in the inspector on a fresh library,
//! selected preview, edit and narrow rail. Selecting across adjacent rows and
//! copying with list focus must copy the highlighted text, never the key.
//! A fresh row click clears the text selection and restores key copying.
use super::*;

#[test]
fn repeated_fields_and_authors_have_distinct_copy_order_in_display_order() {
    let row = |section, value: &str| Value {
        section,
        name: "name".into(),
        value: value.into(),
    };
    let rows = [
        row(Section::Basic, "First title"),
        row(Section::Authors, "Doe, Jo"),
        row(Section::Subjects, "one"),
        row(Section::Identifiers, "00001234"),
        row(Section::Subjects, "two"),
        row(Section::Abstract, "A\nB"),
    ];
    let ordered: Vec<_> = ordered_sections(&rows)
        .flat_map(|(_, fields)| fields)
        .collect();
    assert_eq!(
        ordered
            .iter()
            .map(|(_, field)| field.value.as_str())
            .collect::<Vec<_>>(),
        ["First title", "Doe, Jo", "00001234", "A\nB", "one", "two"]
    );
    // Every value follows its label and precedes the next label.
    assert!(ordered.windows(2).all(|pair| pair[0].0 + 1 < pair[1].0));
}

#[test]
fn copy_text_precedes_key_copy_only_for_unmodified_control_c_and_nonempty_selection() {
    let mut key = gpui::Keystroke {
        key: "c".into(),
        modifiers: gpui::Modifiers::control(),
        key_char: None,
    };
    let text = "  \u{8457}\u{8005} 1\nDoe, Jo\nAbstract line 1\nLine 2";
    assert_eq!(
        selected_copy(&key, || text.to_owned()).as_deref(),
        Some(text)
    );
    assert_eq!(selected_copy(&key, String::new), None);
    key.modifiers.shift = true;
    assert_eq!(selected_copy(&key, || text.to_owned()), None);
    key.modifiers.shift = false;
    key.key = "f".into();
    assert_eq!(selected_copy(&key, || text.to_owned()), None);
}
