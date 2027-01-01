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
/// Call off the UI thread before exiting, even if the observer is already gone.
pub fn close_library(
    worker: Option<super::worker::Worker>,
    refresh: Option<updates::AutoRefresh>,
) -> std::io::Result<()> {
    let writes = worker
        .map(super::worker::Worker::shutdown)
        .transpose()
        .map_err(|_| std::io::Error::other("Library worker failed"));
    // Still flush committed changes if the catalog worker failed.
    let exports = refresh.map(updates::AutoRefresh::finish).transpose();
    writes.and(exports).map(|_| ())
}

#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    pub use reference_storage::{
        AttachmentMode, AttachmentRole, BackupStats, SqliteStore, StorageError,
    };
}
