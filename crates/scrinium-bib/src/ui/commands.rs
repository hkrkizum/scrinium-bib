//! Library actions share a single list across key dispatch, help and search.
mod dialog;
mod host;
mod search;
pub(crate) use self::host::Shortcuts;
use crate::policy::keymap::{ALL, Hit, Issue};
use crate::policy::keymap::{Action, Keymap};
#[cfg(test)]
use crate::ui::label;

#[cfg(test)]
mod tests;
