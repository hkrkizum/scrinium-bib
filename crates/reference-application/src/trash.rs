use reference_domain::ReferenceId;
use thiserror::Error;

use crate::{Library, ReferenceStore};

/// Identifies one particular move of a work to the trash.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrashEntry {
    /// Permanent library identity of the work.
    pub work_id: ReferenceId,
    /// Unique receipt, renewed if the work is restored and trashed again.
    pub id: i64,
}

/// Reason why the selected batch could not be changed.
#[derive(Debug, Error)]
pub enum TrashError<E> {
    /// An item was absent or no longer in the expected state.
    #[error("trash selection has changed")]
    Conflict,
    /// The store could not commit the batch.
    #[error("could not save trash changes")]
    Storage(#[source] E),
}

/// Atomic changes to active works and trash entries.
pub trait TrashStore: ReferenceStore {
    /// Move active works into the trash without removing their data.
    fn move_to_trash(&mut self, ids: &[ReferenceId]) -> Result<(), TrashError<Self::Error>>;

    /// Restore only the given trash receipts.
    fn restore(&mut self, entries: &[TrashEntry]) -> Result<(), TrashError<Self::Error>>;

    /// Remove only the given trash receipts and their works, reserving citation keys.
    fn delete_permanently(&mut self, entries: &[TrashEntry])
    -> Result<(), TrashError<Self::Error>>;
}

impl<S: TrashStore> Library<S> {
    /// Hide active works while retaining identities, bibliographies and memberships.
    pub fn move_to_trash(&mut self, ids: &[ReferenceId]) -> Result<(), TrashError<S::Error>> {
        self.0.move_to_trash(ids)
    }

    /// Return the selected trash entries to the active library.
    pub fn restore(&mut self, entries: &[TrashEntry]) -> Result<(), TrashError<S::Error>> {
        self.0.restore(entries)
    }

    /// Permanently remove the selected works from the library without deleting files.
    pub fn delete_permanently(
        &mut self,
        entries: &[TrashEntry],
    ) -> Result<(), TrashError<S::Error>> {
        self.0.delete_permanently(entries)
    }
}
