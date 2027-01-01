//! Shared status vocabulary for retrieval, inference and background preparation.
use reference_storage::StorageError;

pub(super) type NativeResult<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug)]
pub(crate) enum Failure {
    NoModel,
    Model(String),
    Database,
    Stopped,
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
        Self::Model(error)
    }
}
