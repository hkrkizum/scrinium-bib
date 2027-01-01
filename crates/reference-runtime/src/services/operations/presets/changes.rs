//! Named settings are edited against the version displayed in the dialog.

use std::collections::BTreeMap;

/// One requested change to a named definition.
pub enum Edit<'a, T> {
    New(&'a str, T),
    Rename(&'a str, &'a str),
    Update(&'a str, T),
    Delete(&'a str),
}

pub(crate) fn change<T: Eq>(
    stored: &mut BTreeMap<String, T>,
    shown: &BTreeMap<String, T>,
    edit: Edit<'_, T>,
) -> Result<Option<String>, &'static str> {
    if let Edit::Rename(from, _) | Edit::Delete(from) | Edit::Update(from, _) = &edit
        && (stored.get(*from) != shown.get(*from) || !shown.contains_key(*from))
    {
        return Err("preset-stale");
    }
    let free_name = |text: &str| {
        let name = text.trim();
        if name.is_empty() || name.chars().count() > 120 || text.chars().any(char::is_control) {
            Err("preset-name-error")
        } else if stored.contains_key(name) {
            Err("preset-duplicate")
        } else {
            Ok(name.to_owned())
        }
    };
    let (name, value) = match edit {
        Edit::New(name, value) => (free_name(name)?, value),
        Edit::Rename(from, to) => (free_name(to)?, stored.remove(from).ok_or("preset-stale")?),
        Edit::Update(name, value) => (name.to_owned(), value),
        Edit::Delete(name) => {
            stored.remove(name);
            return Ok(None);
        }
    };
    stored.insert(name.clone(), value);
    Ok(Some(name))
}

#[cfg(test)]
mod tests {
    use super::{Edit::*, change};
    use std::collections::BTreeMap;

    #[test]
    fn named_edits_preserve_values_and_never_replace_a_different_entry() -> Result<(), &'static str>
    {
        let mut map = BTreeMap::new();
        let text = "title:X\nOR year:2025";
        let shown = map.clone();
        assert_eq!(
            change(&mut map, &shown, New("  A ", text))?.as_deref(),
            Some("A")
        );
        change(&mut map, &shown, New("B", "author:Chen"))?;
        let shown = map.clone();
        for edit in [New(" A", "other"), Rename("B", " A ")] {
            assert_eq!(change(&mut map, &shown, edit), Err("preset-duplicate"));
            assert_eq!(map, shown);
        }
        assert_eq!(
            change(&mut map, &shown, Rename("A", "C"))?.as_deref(),
            Some("C")
        );
        assert_eq!(map.get("C"), Some(&text));
        assert!(!map.contains_key("A"));
        assert_eq!(change(&mut map, &shown, Delete("B"))?, None);
        let shown = map.clone();
        change(&mut map, &shown, Update("C", "tag:Birds"))?;
        assert_eq!(map, BTreeMap::from([("C".to_owned(), "tag:Birds")]));
        Ok(())
    }

    #[test]
    fn stale_selection_never_overwrites_or_deletes_another_windows_edits() {
        let shown = BTreeMap::from([("A".to_owned(), 1)]);
        for initial in [BTreeMap::from([("A".to_owned(), 2)]), BTreeMap::new()] {
            for edit in [Delete("A"), Update("A", 3), Rename("A", "B")] {
                let mut map = initial.clone();
                assert_eq!(change(&mut map, &shown, edit), Err("preset-stale"));
                assert_eq!(map, initial);
            }
        }
    }

    #[test]
    fn blank_control_and_oversize_names_are_rejected_without_mutation() {
        let mut map = BTreeMap::new();
        for name in ["  ", "bad\tname", &"x".repeat(121)] {
            assert_eq!(
                change(&mut map, &BTreeMap::new(), New(name, 1)),
                Err("preset-name-error")
            );
        }
        assert!(map.is_empty());
    }
}
