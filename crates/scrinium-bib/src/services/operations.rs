//! Desktop use cases. Commands take plain data, never a window or GPUI entity.
pub(crate) mod duplicates;
pub(crate) mod files;
pub(crate) mod journals;
pub(crate) mod libraries;
pub(crate) mod query;
pub(crate) mod sources;
#[cfg(test)]
pub(crate) use reference_storage as fixtures;

use super::publishing::{Outcome, Registry, Status};
use std::path::Path;
pub(crate) fn refresh(path: &Path) -> Outcome<()> {
    let registry = Registry::local(path)?;
    let mut held = false;
    for link in registry.list()? {
        if !matches!(
            registry.run(&link, None),
            Ok(Status::Same | Status::Updated)
        ) {
            held = true;
        }
    }
    if held { Err("sync-held") } else { Ok(()) }
}
