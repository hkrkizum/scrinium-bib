//! Library actions share a single list across key dispatch, help and search.
mod dialog;
mod host;
pub(crate) use self::host::Shortcuts;
use crate::label;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

// Keep stable file identifiers independent of translations and display order.
macro_rules! actions {
    ($($action:ident => ($text:literal, $key:literal, $aliases:literal)),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize, Deserialize)]
        #[serde(rename_all = "kebab-case")]
        pub(crate) enum Action { $($action),+ }
        const ALL: &[Action] = &[$(Action::$action),+];
        impl Action {
            pub(crate) fn text(self) -> &'static str {match self { $(Self::$action => $text),+ }}
            fn default_key(self) -> &'static str {match self { $(Self::$action => $key),+ }}
            fn aliases(self) -> &'static str {match self { $(Self::$action => $aliases),+ }}
        }
    };
}
actions! {
    Find => ("shortcuts-focus", "Ctrl+F", "search find focus"),
    Advanced => ("detailed-search", "Ctrl+Shift+F", "advanced search query"),
    New => ("register", "Ctrl+N", "new add paper reference"),
    Import => ("import-open", "", "import ris endnote bibtex nbib"),
    Edit => ("shortcuts-edit", "F2", "edit reference"),
    Save => ("shortcuts-save", "Ctrl+S", "save edit"),
    Files => ("shortcuts-files", "P", "files pdf attach"),
    Cite => ("shortcuts-cite", "Ctrl+Shift+C", "copy cite citation project"),
    Keys => ("shortcuts-copy", "Ctrl+C", "copy key"),
    Project => ("project-new-button", "Ctrl+Shift+N", "new project quarto"),
    Existing => ("project-existing-title", "Ctrl+Shift+O", "open existing project bib json"),
    Manuscript => ("cmd-manuscript", "", "new project word writer docx odt"),
    Preflight => ("record-verify", "", "submission record check project revision"),
    InspectCitations => ("repair-title", "", "check repair citations project"),
    Preview => ("cmd-preview", "", "preview manuscript word writer docx odt"),
    Lists => ("cmd-lists", "", "citation lists"),
    Styles => ("styles-header", "", "styles csl manager"),
    Sort => ("shortcuts-sort", "Ctrl+0", "reset sort"),
    Duplicates => ("duplicates", "", "find duplicates merge"),
    Index => ("library-index-verify", "", "verify search index"),
    Library => ("library-manager", "", "library manage switch"),
    Backup => ("cmd-backup", "", "backup restore"),
    Settings => ("prefs-heading", "", "settings preferences config"),
    Help => ("shortcuts-title", "Ctrl+K Ctrl+S", "keyboard shortcuts help"),
    Bindings => ("cmd-bindings", "", "remap keybindings keyboard settings shortcuts"),
    Palette => ("cmd-palette", "Ctrl+Shift+P", "command palette"),
    Licenses => ("licenses", "", "oss licenses"),
}

impl Action {
    fn list_only(self) -> bool {
        matches!(self, Self::Keys | Self::Cite | Self::Files)
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Keymap {
    #[serde(default)]
    bindings: BTreeMap<Action, String>,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Issue {
    Invalid,
    NeedsSecondKey,
    Conflict(Action),
}

#[derive(Debug, PartialEq, Eq)]
enum Hit {
    Prefix,
    Run(Action),
    None,
}

fn valid_stroke(text: &str, allow_plain: bool) -> bool {
    let key = text.strip_prefix("Ctrl+").unwrap_or(text);
    let key = key.strip_prefix("Alt+").unwrap_or(key);
    let key = key.strip_prefix("Shift+").unwrap_or(key);
    let function = key.strip_prefix('F').is_some_and(|n| {
        n.parse::<u8>().is_ok_and(|n| (1..=12).contains(&n)) && !n.starts_with('0')
    });
    let letter = key.len() == 1
        && key
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit());
    (function || letter && (allow_plain || text.starts_with("Ctrl+") || text.starts_with("Alt+")))
        && !matches!(text, "Alt+F4" | "Ctrl+F4")
        && !text.starts_with("Ctrl+Alt+")
}

fn valid(action: Action, keys: &str) -> bool {
    if keys.is_empty() {
        return true;
    }
    let (first, second) = keys
        .split_once(' ')
        .map_or((keys, None), |(a, b)| (a, Some(b)));
    if matches!(
        first,
        "Ctrl+A" | "Ctrl+X" | "Ctrl+V" | "Ctrl+Z" | "Ctrl+Shift+Z" | "Ctrl+Y"
    ) || first == "Ctrl+C" && (action != Action::Keys || second.is_some())
    {
        return false;
    }
    valid_stroke(first, action.list_only() && second.is_none())
        && second.is_none_or(|s| valid_stroke(s, true))
}

fn collides(a: &str, b: &str) -> bool {
    !a.is_empty()
        && !b.is_empty()
        && (a == b
            || a.split_once(' ').is_some_and(|(first, _)| first == b)
            || b.split_once(' ').is_some_and(|(first, _)| first == a))
}

impl Keymap {
    pub(crate) fn display(&self, name: &'static str, fallback: &'static str) -> &str {
        if let Some(&action) = ALL.iter().find(|a| a.text() == name) {
            let value = self.get(action);
            if value.is_empty() {
                label("cmd-unbound")
            } else {
                value
            }
        } else {
            label(fallback)
        }
    }

    pub(crate) fn extra(&self) -> Vec<(&'static str, &'static str)> {
        ALL.iter()
            .filter(|a| a.default_key().is_empty() && !self.get(**a).is_empty())
            .map(|a| (a.text(), ""))
            .collect()
    }

    pub(crate) fn get(&self, action: Action) -> &str {
        self.bindings
            .get(&action)
            .map_or(action.default_key(), String::as_str)
    }

    fn check(&self, action: Action, keys: &str) -> Result<(), Issue> {
        if !valid(action, keys) {
            return Err(Issue::Invalid);
        }
        if let Some(&other) = ALL
            .iter()
            .find(|&&a| a != action && collides(keys, self.get(a)))
        {
            if self
                .get(other)
                .split_once(' ')
                .is_some_and(|(first, _)| first == keys)
            {
                return Err(Issue::NeedsSecondKey);
            }
            return Err(Issue::Conflict(other));
        }
        Ok(())
    }

    pub(crate) fn validate(&self) -> Result<(), Issue> {
        ALL.iter().try_for_each(|&a| self.check(a, self.get(a)))
    }

    fn assign(&mut self, action: Action, keys: &str) -> Result<(), Issue> {
        self.check(action, keys)?;
        if keys == action.default_key() {
            self.bindings.remove(&action);
        } else {
            self.bindings.insert(action, keys.to_owned());
        }
        Ok(())
    }

    fn resolve(&self, prefix: &str, key: &str, in_list: bool) -> Hit {
        let mut hit = Hit::None;
        for &action in ALL {
            if action.list_only() && !in_list {
                continue;
            }
            let chord = self.get(action);
            match chord.split_once(' ') {
                Some((a, b)) if a == prefix && b == key => return Hit::Run(action),
                Some((a, _)) if prefix.is_empty() && a == key => hit = Hit::Prefix,
                None if !key.is_empty() && prefix.is_empty() && chord == key => {
                    return Hit::Run(action);
                }
                _ => {}
            }
        }
        hit
    }

    fn filter(&self, query: &str) -> Vec<Action> {
        let query = query.to_lowercase();
        ALL.iter()
            .copied()
            .filter(|a| {
                let text =
                    format!("{} {} {}", label(a.text()), a.aliases(), self.get(*a)).to_lowercase();
                query.split_whitespace().all(|w| text.contains(w))
            })
            .collect()
    }
}
