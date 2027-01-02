//! Publish committed scope independently of the lifetime of the submitting view.
use crate::services::committed::{Commit, Indexing};
use reference_services::catalog::{Event, Failure};
use reference_storage::{SqliteStore, StorageError};
use std::path::Path;

/// Map adapter-specific failures before delivering them to clients.
pub fn storage_failure(error: StorageError) -> Failure {
    if matches!(error, StorageError::AttachmentHashMismatch) {
        Failure::EditedPdf
    } else if error.is_busy() {
        Failure::Busy
    } else {
        Failure::Storage
    }
}

// Failures, reads and the separately dispatched publication never invalidate
// the library. Keep this exhaustive as more command results are introduced.
fn committed<P>(event: &Event<P>) -> Option<Commit> {
    match event {
        Event::Registered(result) | Event::Edited(result) => {
            result.as_ref().ok().copied().map(Commit::Paper)
        }
        Event::LabelSaved(result) => result.is_ok().then_some(Commit::Organization),
        Event::MembershipSet(result) | Event::TrashChanged(result) => {
            result.is_ok().then_some(Commit::Organization)
        }
        Event::OpenFailed(_)
        | Event::Cleanup(_)
        | Event::Published { .. }
        | Event::Index { .. }
        | Event::Rows { .. }
        | Event::Detail { .. }
        | Event::Keys { .. }
        | Event::Searched { .. } => None,
    }
}

pub(super) struct Delivery<'a, P> {
    path: &'a Path,
    indexing: &'a Indexing,
    events: &'a async_channel::Sender<Event<P>>,
}

impl<'a, P> Delivery<'a, P> {
    pub(super) fn new(
        path: &'a Path,
        indexing: &'a Indexing,
        events: &'a async_channel::Sender<Event<P>>,
    ) -> Self {
        Self {
            path,
            indexing,
            events,
        }
    }

    pub(super) fn cleanup(&self, count: Result<usize, StorageError>) {
        if !matches!(count, Ok(0)) {
            // A closed observer cannot receive warnings. The commit is final.
            let _ = self
                .events
                .try_send(Event::Cleanup(count.map_err(storage_failure)));
        }
    }

    pub(super) fn finish(&self, event: Event<P>, purge: bool) {
        if let Some(change) = committed(&event) {
            change.announce_with_indexing(self.path, self.indexing);
        }
        // A cleanup warning follows the acknowledgement. Its read can fail
        // independently and must never change a successful purge into a failure.
        let check = purge && matches!(event, Event::TrashChanged(Ok(())));
        // Dropping a window cannot cancel the accepted writes still in the queue.
        let _ = self.events.try_send(event);
        if check && !self.events.is_closed() {
            self.cleanup(SqliteStore::read_pending_attachment_cleanup(self.path));
        }
    }
}
