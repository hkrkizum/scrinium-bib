use reference_domain::ReferenceId;
pub use reference_domain::TrashEntry;
use thiserror::Error;

use crate::library::Library;

/// Post-commit result. Neither state calls for repeating the deletion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Cleanup {
    /// No managed copy is waiting for cleanup.
    Complete,
    /// A retry or inspection is needed. The durable queue is authoritative.
    Pending,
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
pub trait TrashStore {
    /// Failure reported by the persistence implementation.
    type Error: std::error::Error + 'static;

    /// Move active works into the trash without removing their data.
    fn move_to_trash(&mut self, ids: &[ReferenceId]) -> Result<(), TrashError<Self::Error>>;

    /// Read a receipt for review in the current session before asking for consent.
    fn trash_entry(&self, work: ReferenceId) -> Result<TrashEntry, Self::Error>;

    /// Whether the entire selection belongs to this open catalog.
    fn owns_trash(&self, entries: &[TrashEntry]) -> bool;

    /// Restore only the given trash receipts.
    fn restore(&mut self, entries: &[TrashEntry]) -> Result<(), TrashError<Self::Error>>;

    /// Remove only the given trash receipts and their works, reserving citation keys.
    fn delete_permanently(
        &mut self,
        entries: &[TrashEntry],
    ) -> Result<Cleanup, TrashError<Self::Error>>;
}

impl<S: TrashStore> Library<S> {
    /// Hide active works while retaining identities, bibliographies and memberships.
    pub fn move_to_trash(&mut self, ids: &[ReferenceId]) -> Result<(), TrashError<S::Error>> {
        self.0.move_to_trash(ids)
    }

    /// Capture an individual receipt before displaying the confirmation.
    pub fn trash_entry(&self, work: ReferenceId) -> Result<TrashEntry, S::Error> {
        self.0.trash_entry(work)
    }

    /// Check the selection owner before starting a backup or other side effect.
    pub fn owns_trash(&self, entries: &[TrashEntry]) -> bool {
        self.0.owns_trash(entries)
    }

    /// Return the selected trash entries to the active library.
    pub fn restore(&mut self, entries: &[TrashEntry]) -> Result<(), TrashError<S::Error>> {
        self.0.restore(entries)
    }

    /// Permanently remove selected works and managed copies. Keep external files.
    pub fn delete_permanently(
        &mut self,
        entries: &[TrashEntry],
    ) -> Result<Cleanup, TrashError<S::Error>> {
        self.0.delete_permanently(entries)
    }
}
