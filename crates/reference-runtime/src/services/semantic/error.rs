//! Shared status vocabulary for retrieval, inference and background preparation.
use reference_storage::StorageError;

// The transport API reports startup failures as strings.
pub(super) const WORKER_UNAVAILABLE: &str = "Offline worker unavailable";

#[derive(Debug)]
pub enum Failure {
    NoModel,
    Model(String),
    Database,
    Stopped,
    /// The selected worker could not be started.
    Worker,
    Stale,
    Trash,
    Empty,
    Protected,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Failure {}

impl From<StorageError> for Failure {
    fn from(_: StorageError) -> Self {
        Self::Database
    }
}

impl From<String> for Failure {
    fn from(error: String) -> Self {
        if error == WORKER_UNAVAILABLE {
            Self::Worker
        } else {
            Self::Model(error)
        }
    }
}
