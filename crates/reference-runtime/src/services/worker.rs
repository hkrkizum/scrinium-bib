//! Accept catalog commands, coordinate queue cancellation and serialize SQLite access.
mod delivery;
mod queue;
#[cfg(test)]
mod tests;

pub use self::delivery::storage_failure;
use super::committed::Indexing;

use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};

use crate::contracts::{PublicationSession, PublishRequest};
pub use crate::contracts::{Query, Scope, SearchField};
use reference_application::Library;
pub use reference_services::catalog::{Command, Event, Failure};
use reference_storage::{LibraryFile, SqliteStore, StorageError};

/// Sole sender for the database thread. Dropping it closes the request queue.
pub struct Worker {
    pub(super) database: PathBuf,
    session: PublicationSession,
    commands: queue::Sender,
    thread: JoinHandle<()>,
}

// Dropping the receiver cancels only reads. Match explicitly so that adding a
// command requires choosing whether it must still drain at shutdown.
fn needs_receiver(command: &Command) -> bool {
    match command {
        Command::Index(_)
        | Command::Rows { .. }
        | Command::Detail { .. }
        | Command::Keys(_)
        | Command::Search(_) => true,
        Command::Register { .. }
        | Command::Edit { .. }
        | Command::CreateLabel { .. }
        | Command::RenameLabel { .. }
        | Command::SetMembership { .. }
        | Command::MoveToTrash(_)
        | Command::Restore(_)
        | Command::DeletePermanently(_)
        | Command::Publish(_) => false,
    }
}

impl Worker {
    /// Start a local catalog with project publication and backup policy installed.
    pub fn local(
        path: PathBuf,
    ) -> std::io::Result<(
        Self,
        async_channel::Receiver<Event<super::publishing::projects::Published>>,
    )> {
        Self::local_with_indexing(path, Indexing::default())
    }

    /// Start a local catalog whose committed updates retain the chosen workers.
    pub fn local_with_indexing(
        path: PathBuf,
        indexing: Indexing,
    ) -> std::io::Result<(
        Self,
        async_channel::Receiver<Event<super::publishing::projects::Published>>,
    )> {
        use crate::{config, services::backups};
        Worker::start_with_indexing(
            path,
            crate::services::publishing::publish,
            |db| {
                if config::app()
                    .map_err(|_| Failure::Backup)?
                    .backup
                    .before_bulk_delete
                {
                    backups::before_change(db).map_err(|_| Failure::Backup)?;
                }
                Ok(())
            },
            indexing,
        )
    }

    /// Execute writes together with injected publication and backup operations
    /// on a single thread, preserving the order in which the UI submitted them.
    pub fn start<P: Send + 'static>(
        path: PathBuf,
        publish: impl Fn(&PublishRequest) -> Result<P, &'static str> + Send + 'static,
        before_delete: impl Fn(&Path) -> Result<(), Failure> + Send + 'static,
    ) -> std::io::Result<(Self, async_channel::Receiver<Event<P>>)> {
        Self::start_with_indexing(path, publish, before_delete, Indexing::default())
    }

    /// Inject publication, backup and indexing for an alternate host.
    pub fn start_with_indexing<P: Send + 'static>(
        path: PathBuf,
        publish: impl Fn(&PublishRequest) -> Result<P, &'static str> + Send + 'static,
        before_delete: impl Fn(&Path) -> Result<(), Failure> + Send + 'static,
        indexing: Indexing,
    ) -> std::io::Result<(Self, async_channel::Receiver<Event<P>>)> {
        Self::start_with(path, publish, before_delete, indexing, |path| {
            SqliteStore::open_existing(path)
        })
    }

    fn start_with<P: Send + 'static>(
        path: PathBuf,
        publish: impl Fn(&PublishRequest) -> Result<P, &'static str> + Send + 'static,
        before_delete: impl Fn(&Path) -> Result<(), Failure> + Send + 'static,
        indexing: Indexing,
        open: impl FnOnce(&Path) -> Result<SqliteStore, StorageError> + Send + 'static,
    ) -> std::io::Result<(Self, async_channel::Receiver<Event<P>>)> {
        // Capture before returning the session to its caller. A queued write
        // must not follow a replacement made before the new thread starts.
        let opening = LibraryFile::capture(&path);
        let session = PublicationSession::default();
        let owner = session.clone();
        let (commands, requests) = queue::channel();
        let (events, receiver) = async_channel::unbounded();
        let database = path.clone();
        let thread = thread::Builder::new()
            .name("library".into())
            .spawn(move || {
                let opened = || -> Result<_, StorageError> {
                    let file = opening?;
                    let store = open(&path)?;
                    if LibraryFile::capture(&path)? != file {
                        return Err(StorageError::InvalidField("changed library"));
                    }
                    Ok((store, file))
                };
                let (store, file) = match opened() {
                    Ok(store) => store,
                    Err(error) => {
                        drop(requests);
                        // The window may already have closed while opening the file.
                        let _ = events.try_send(Event::OpenFailed(storage_failure(error)));
                        return;
                    }
                };
                // A publication opens a separate connection. Never redirect a stale
                // request to a different library, even if its row IDs match.
                let publish = |request: &PublishRequest| {
                    if !owner.owns(request)
                        || request.db != path
                        || LibraryFile::capture(&path).as_ref().ok() != Some(&file)
                    {
                        return Err("sync-library");
                    }
                    publish(request)
                };
                let delivery = delivery::Delivery::new(&path, &indexing, &events);
                delivery.cleanup(store.pending_attachment_cleanup());
                requests.interrupt_with(store.interrupt_handle());
                let mut library = Library::new(store);
                while let Some(command) = requests.receive() {
                    if events.is_closed() && needs_receiver(&command) {
                        continue;
                    }
                    let purge = matches!(command, Command::DeletePermanently(_));
                    let event = execute(&mut library, command, publish, || before_delete(&path));
                    if matches!(event, Event::Index { .. }) && !requests.finish_search() {
                        continue;
                    }
                    delivery.finish(event, purge);
                }
            })?;
        Ok((
            Self {
                database,
                commands,
                thread,
                session,
            },
            receiver,
        ))
    }

    /// Bind a publication to the current catalog before queueing it.
    pub fn publication_session(&self) -> PublicationSession {
        self.session.clone()
    }

    /// Report a full or disconnected queue without blocking the UI.
    pub fn send(&self, command: Command) -> Result<(), Failure> {
        self.commands.try_send(command)
    }

    /// Drain accepted writes after the window closes. This waits for the thread.
    pub fn shutdown(self) -> Result<(), Failure> {
        drop(self.commands);
        self.thread.join().map_err(|_| Failure::Storage)
    }
}

fn execute<P>(
    library: &mut Library<SqliteStore>,
    command: Command,
    publish: impl FnOnce(&PublishRequest) -> Result<P, &'static str>,
    before_delete: impl FnOnce() -> Result<(), Failure>,
) -> Event<P> {
    reference_services::catalog::execute(library, command, publish, before_delete, storage_failure)
}
