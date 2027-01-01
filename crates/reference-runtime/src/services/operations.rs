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

#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    pub use reference_storage::{
        AttachmentMode, AttachmentRole, BackupStats, SqliteStore, StorageError,
    };
}
