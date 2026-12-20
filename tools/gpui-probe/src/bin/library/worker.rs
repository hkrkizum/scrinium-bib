use std::path::PathBuf;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::{self, JoinHandle};

use reference_application::{
    Library, RegistrationError, SearchFilter, SearchPage, SearchRequest, SearchSort,
};
use reference_domain::{Bibliography, ReferenceId};
use reference_storage::SqliteStore;

/// Owned inputs that can leave the UI thread.
pub(super) enum Command {
    Register { key: String, work: Bibliography },
    Search(Query),
}

/// Owned equivalent of a search request for crossing the thread boundary.
#[derive(Clone)]
pub(super) struct Query {
    pub key_mode: bool,
    pub term: String,
    pub sort: SearchSort,
    pub offset: u32,
    pub limit: u32,
    pub generation: u64,
}

impl Query {
    /// Clearing either input mode returns the full list.
    pub(super) fn request(&self) -> SearchRequest<'_> {
        SearchRequest {
            filter: if self.key_mode && !self.term.is_empty() {
                SearchFilter::CitationKey(&self.term)
            } else {
                SearchFilter::TitleContains(&self.term)
            },
            sort: self.sort,
            offset: self.offset,
            limit: self.limit,
            generation: self.generation,
        }
    }
}

/// Only error categories cross the worker boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Failure {
    DuplicateKey,
    InvalidKey,
    Storage,
}

/// Search failures carry the request generation so stale errors can be discarded.
pub(super) enum Event {
    Registered(Result<ReferenceId, Failure>),
    Searched {
        generation: u64,
        result: Result<SearchPage, Failure>,
    },
    OpenFailed,
}

/// Sole sender for the database thread. Dropping it closes the request queue.
pub(super) struct Worker {
    commands: SyncSender<Command>,
    thread: JoinHandle<()>,
}

impl Worker {
    /// Open the library and process commands in order on a dedicated thread.
    pub(super) fn start(path: PathBuf) -> std::io::Result<(Self, async_channel::Receiver<Event>)> {
        let (commands, requests) = sync_channel(16);
        let (events, receiver) = async_channel::unbounded();
        let thread = thread::Builder::new()
            .name("library".into())
            .spawn(move || {
                let Ok(store) = SqliteStore::open(path) else {
                    drop(requests);
                    // The window may already have closed while opening the file.
                    let _ = events.try_send(Event::OpenFailed);
                    return;
                };
                let mut library = Library::new(store);
                for command in requests {
                    if events.is_closed() && matches!(command, Command::Search(_)) {
                        continue;
                    }
                    let event = execute(&mut library, command);
                    // Losing the window must not cancel queued registrations.
                    let _ = events.try_send(event);
                }
            })?;
        Ok((Self { commands, thread }, receiver))
    }

    /// Report a full or disconnected queue without blocking the UI.
    pub(super) fn send(&self, command: Command) -> Result<(), Failure> {
        self.commands
            .try_send(command)
            .map_err(|_| Failure::Storage)
    }

    /// Drain accepted writes after the window closes. This waits for the thread.
    pub(super) fn shutdown(self) -> Result<(), Failure> {
        drop(self.commands);
        self.thread.join().map_err(|_| Failure::Storage)
    }
}

fn execute(library: &mut Library<SqliteStore>, command: Command) -> Event {
    match command {
        Command::Register { key, work } => {
            Event::Registered(library.register(&key, &work).map_err(|error| match error {
                RegistrationError::DuplicateCitationKey => Failure::DuplicateKey,
                RegistrationError::InvalidCitationKey => Failure::InvalidKey,
                RegistrationError::Storage(_) => Failure::Storage,
            }))
        }
        Command::Search(query) => {
            let result = library
                .search(query.request())
                .map_err(|_| Failure::Storage);
            Event::Searched {
                generation: query.generation,
                result,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_domain::ReferenceKind;

    type TestResult = Result<(), Box<dyn std::error::Error>>;

    fn register(key: &str) -> Command {
        Command::Register {
            key: key.into(),
            work: Bibliography {
                kind: ReferenceKind::Report,
                title: "A pilot study".into(),
                authors: Vec::new(),
                year: None,
                container_title: None,
                doi: None,
            },
        }
    }

    fn search(key_mode: bool, term: &str) -> Command {
        Command::Search(Query {
            key_mode,
            term: term.into(),
            sort: SearchSort::Registration,
            offset: 0,
            limit: 1,
            generation: 7,
        })
    }

    #[test]
    fn failed_registrations_do_not_interrupt_search_or_restart() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite");
        let (worker, events) = Worker::start(path.clone())?;
        worker.send(register("alpha")).map_err(|_| "queue closed")?;
        let Event::Registered(Ok(id)) = events.recv_blocking()? else {
            return Err("registration failed".into());
        };
        for (key, failure) in [("alpha", Failure::DuplicateKey), (" ", Failure::InvalidKey)] {
            worker.send(register(key)).map_err(|_| "queue closed")?;
            assert!(matches!(events.recv_blocking()?, Event::Registered(Err(e)) if e == failure));
        }
        worker
            .send(search(false, "PILOT"))
            .map_err(|_| "queue closed")?;
        let Event::Searched {
            generation: 7,
            result: Ok(page),
        } = events.recv_blocking()?
        else {
            return Err("title search failed".into());
        };
        assert_eq!(page.total, 1);
        assert_eq!(page.generation, 7);
        assert_eq!(page.records[0].id, id);
        drop(worker);
        assert!(events.recv_blocking().is_err());

        let (worker, events) = Worker::start(path)?;
        worker
            .send(search(true, "alpha"))
            .map_err(|_| "queue closed")?;
        assert!(
            matches!(events.recv_blocking()?, Event::Searched { result: Ok(saved), .. } if saved == page)
        );
        worker.shutdown().map_err(|_| "shutdown failed")?;
        Ok(())
    }

    #[test]
    fn clearing_the_key_filter_restores_the_requested_page_and_total() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (worker, events) = Worker::start(dir.path().join("library.sqlite"))?;
        for key in ["first", "second"] {
            worker.send(register(key)).map_err(|_| "queue closed")?;
            assert!(matches!(events.recv_blocking()?, Event::Registered(Ok(_))));
        }
        worker
            .send(Command::Search(Query {
                key_mode: true,
                term: String::new(),
                sort: SearchSort::Registration,
                offset: 1,
                limit: 1,
                generation: 8,
            }))
            .map_err(|_| "queue closed")?;
        let Event::Searched {
            generation: 8,
            result: Ok(page),
        } = events.recv_blocking()?
        else {
            return Err("page request failed".into());
        };
        assert_eq!(page.total, 2);
        assert_eq!(page.records.len(), 1);
        assert_eq!(page.records[0].citation_key.as_str(), "second");
        worker.shutdown().map_err(|_| "shutdown failed")?;
        Ok(())
    }

    #[test]
    fn shutdown_drains_accepted_writes_after_the_window_closes() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite");
        let (worker, events) = Worker::start(path.clone())?;
        drop(events);
        for key in ["alpha", "beta"] {
            worker.send(register(key)).map_err(|_| "queue closed")?;
        }
        worker.shutdown().map_err(|_| "shutdown failed")?;
        let library = Library::new(SqliteStore::open(path)?);
        assert_eq!(library.list()?.len(), 2);
        Ok(())
    }

    #[test]
    fn open_failure_reports_no_path_and_closes_the_queue() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (worker, events) = Worker::start(dir.path().to_owned())?;
        assert!(matches!(events.recv_blocking()?, Event::OpenFailed));
        assert!(events.recv_blocking().is_err());
        assert_eq!(worker.send(register("alpha")), Err(Failure::Storage));
        Ok(())
    }
}
