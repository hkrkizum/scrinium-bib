//! Desktop use cases. Commands take plain data, never a window or GPUI entity.
pub(crate) mod duplicates;
pub(crate) mod files;
pub(crate) mod journals;
pub(crate) mod libraries;
pub(crate) mod query;
pub(crate) mod record;
pub(crate) mod repair;
pub(crate) mod sources;
pub(crate) mod styles;
use super::publishing::{Outcome, Registry, Status};
use std::path::Path;
pub(crate) fn refresh(path: &Path, batch: &crate::config::changes::Batch) -> Outcome<()> {
    let registry = Registry::local(path)?;
    let mut held = false;
    for link in registry
        .list()?
        .into_iter()
        .filter(|link| link.affected(batch))
    {
        if !matches!(
            registry.run(&link, None),
            Ok(Status::Same | Status::Updated)
        ) {
            held = true;
        }
    }
    if held { Err("sync-held") } else { Ok(()) }
}

#[cfg(test)]
pub(crate) mod fixtures {
    pub(crate) use reference_storage::{
        AttachmentMode, AttachmentRole, BackupStats, SqliteStore, StorageError,
    };
}
