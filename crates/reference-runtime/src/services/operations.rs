//! Desktop use cases. Commands take plain data, never a window or GPUI entity.
pub mod documents;
pub mod duplicates;
pub mod files;
pub mod formatting;
pub mod journals;
pub mod libraries;
pub mod presets;
pub mod projects;
pub mod query;
pub mod record;
pub mod repair;
pub mod sources;
pub mod styles;
use super::publishing::{Outcome, Registry, Status};
use std::path::Path;
pub fn refresh(path: &Path, batch: &crate::config::changes::Batch) -> Outcome<()> {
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

#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    pub use reference_storage::{
        AttachmentMode, AttachmentRole, BackupStats, SqliteStore, StorageError,
    };
}
