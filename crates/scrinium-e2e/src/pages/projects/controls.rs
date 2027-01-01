//! Shared assertions and interactions for project dialogs.
use crate::{driver::Desktop, environment::Result};
pub(super) fn ensure(valid: bool, error: &'static str) -> Result {
    if valid { Ok(()) } else { Err(error.into()) }
}

pub(super) fn replace(d: &Desktop, text: &str, submit: bool) -> Result {
    d.copy(text)?;
    if submit {
        d.key(&["ctrl+a", "ctrl+v", "Return"])
    } else {
        d.key(&["ctrl+a", "ctrl+v"])
    }
}

pub(super) fn restored(d: &Desktop, toolbar: &[u8]) -> Result {
    d.wait(
        "dialog dismissed",
        || Ok(d.toolbar_background()? == toolbar),
    )
}
