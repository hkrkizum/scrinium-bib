//! Local use cases. Commands take plain data, never a window or GPUI entity.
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
pub mod updates;

/// Drain accepted catalog writes first, then publish the changes they emitted.
/// Persist automatic index updates for the supplied libraries, or for all
/// queued libraries if neither handle is supplied. Do not wait for inference.
/// Call off the UI thread before exiting, even if the observer is already gone.
pub fn close_library(
    worker: Option<super::worker::Worker>,
    refresh: Option<updates::AutoRefresh>,
) -> std::io::Result<()> {
    let paths = worker
        .iter()
        .map(|worker| worker.database.clone())
        .chain(refresh.iter().map(|refresh| refresh.database.clone()))
        .collect::<Vec<_>>();
    let writes = worker
        .map(super::worker::Worker::shutdown)
        .transpose()
        .map_err(|_| std::io::Error::other("Library worker failed"));
    // Still flush committed changes if the catalog worker failed.
    let exports = refresh.map(updates::AutoRefresh::finish).transpose();
    let indexes = super::committed::persist_indexes(&paths).map_err(std::io::Error::other);
    writes.and(exports).and(indexes)
}

#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    pub use reference_storage::{
        AttachmentMode, AttachmentRole, BackupStats, SqliteStore, StorageError,
    };
}
