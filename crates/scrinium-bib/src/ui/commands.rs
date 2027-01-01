//! Library actions share a single list across key dispatch, help and search.
mod dialog;
mod host;
mod search;
pub(crate) use self::host::Shortcuts;
use crate::policy::keymap::{ALL, Hit, Issue};
use crate::policy::keymap::{Action, Keymap};
use crate::ui::label;

#[cfg(test)]
mod tests;

/// Display the current binding alongside a localized shortcut label.
pub(super) trait ShortcutLabel {
    fn display(&self, name: &'static str, fallback: &'static str) -> &str;
}

impl ShortcutLabel for Keymap {
    fn display(&self, name: &'static str, fallback: &'static str) -> &str {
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
}
