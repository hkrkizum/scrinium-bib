//! Join persisted model settings with transient background failures for display.
use super::{Failure, Settings, index, jobs};
use std::path::Path;

pub(crate) fn settings(path: &Path) -> Result<Settings, Failure> {
    let mut shown = index::settings(path)?;
    if shown.model.as_ref().is_some_and(|m| m.automatic)
        && let Some(reason) = jobs::last_failure(path)
    {
        shown.usage.pending = true;
        shown.usage.failure = reason.to_owned();
    }
    Ok(shown)
}
