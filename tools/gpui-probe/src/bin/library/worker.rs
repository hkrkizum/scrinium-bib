use std::path::PathBuf;
use std::sync::mpsc::{SyncSender, sync_channel};
use std::thread::{self, JoinHandle};

use reference_application::{
    BrowsePage, EditError, LabelError, Library, RegistrationError, SearchFilter, SearchRequest,
    SearchSort,
};
use reference_domain::{Bibliography, Label, LabelId, LabelKind, Reference, ReferenceId};
use reference_storage::SqliteStore;

/// Owned inputs that can leave the UI thread.
pub(super) enum Command {
    Register {
        key: String,
        work: Bibliography,
    },
    Edit {
        original: Box<Reference>,
        work: Bibliography,
    },
    CreateLabel {
        kind: LabelKind,
        name: String,
    },
    RenameLabel {
        original: Label,
        name: String,
    },
    SetMembership {
        label: LabelId,
        ids: Vec<ReferenceId>,
        assigned: bool,
    },
    Search(Query),
}

/// Owned equivalent of a search request for crossing the thread boundary.
#[derive(Clone)]
pub(super) struct Query {
    pub key_mode: bool,
    pub term: String,
    pub label: Option<LabelId>,
    pub sort: SearchSort,
    pub offset: u32,
    pub limit: u32,
    pub generation: u64,
}

impl Query {
    /// Clearing the text filter keeps the selected label.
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
    InvalidTitle,
    InvalidName,
    DuplicateName,
    NotFound,
    Conflict,
    Storage,
}

impl<E> From<LabelError<E>> for Failure {
    fn from(error: LabelError<E>) -> Self {
        match error {
            LabelError::InvalidName => Self::InvalidName,
            LabelError::DuplicateName => Self::DuplicateName,
            LabelError::NotFound => Self::NotFound,
            LabelError::Conflict => Self::Conflict,
            LabelError::Storage(_) => Self::Storage,
        }
    }
}

/// Search failures carry the request generation so stale errors can be discarded.
pub(super) enum Event {
    Registered(Result<ReferenceId, Failure>),
    Edited(Result<ReferenceId, Failure>),
    LabelSaved(Result<Label, Failure>),
    MembershipSet(Result<(), Failure>),
    Searched {
        generation: u64,
        result: Result<BrowsePage, Failure>,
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
                    // Losing the window must not cancel queued writes.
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
        Command::Edit { original, work } => Event::Edited(
            library
                .edit(&original, &work)
                .map(|()| original.id)
                .map_err(|error| match error {
                    EditError::NotFound => Failure::NotFound,
                    EditError::Conflict => Failure::Conflict,
                    EditError::InvalidTitle => Failure::InvalidTitle,
                    EditError::Storage(_) => Failure::Storage,
                }),
        ),
        Command::CreateLabel { kind, name } => {
            Event::LabelSaved(library.create_label(kind, &name).map_err(Failure::from))
        }
        Command::RenameLabel { original, name } => Event::LabelSaved(
            library
                .rename_label(&original, &name)
                .map_err(Failure::from),
        ),
        Command::SetMembership {
            label,
            ids,
            assigned,
        } => Event::MembershipSet(
            library
                .set_membership(label, &ids, assigned)
                .map_err(Failure::from),
        ),
        Command::Search(query) => {
            let result = library
                .browse(query.request(), query.label)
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

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    fn submitter<'a>(
        worker: &'a Worker,
        events: &'a async_channel::Receiver<Event>,
    ) -> impl Fn(Command) -> TestResult<Event> + Copy + 'a {
        move |command| {
            worker.send(command).map_err(|_| "queue closed")?;
            Ok(events.recv_blocking()?)
        }
    }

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
            label: None,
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
            result: Ok(BrowsePage { page, .. }),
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
            matches!(events.recv_blocking()?, Event::Searched { result: Ok(saved), .. } if saved.page == page)
        );
        worker.shutdown().map_err(|_| "shutdown failed")?;
        Ok(())
    }

    #[test]
    fn edits_keep_the_key_and_report_invalid_missing_and_stale_writes() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (worker, events) = Worker::start(dir.path().join("library.sqlite"))?;
        let submit = submitter(&worker, &events);
        let Event::Registered(Ok(id)) = submit(register("alpha"))? else {
            return Err("registration failed".into());
        };
        let Event::Searched {
            result: Ok(BrowsePage { page, .. }),
            ..
        } = submit(search(false, "pilot"))?
        else {
            return Err("title search failed".into());
        };
        let original = page.records.into_iter().next().ok_or("missing work")?;
        let edit = |id, title: &str| {
            let mut snapshot = original.clone();
            snapshot.id = id;
            Command::Edit {
                original: Box::new(snapshot),
                work: Bibliography {
                    title: title.into(),
                    ..original.bibliography.clone()
                },
            }
        };
        for (command, expected) in [
            (edit(id, " "), Err(Failure::InvalidTitle)),
            (
                edit(ReferenceId(id.0 + 1), "Missing"),
                Err(Failure::NotFound),
            ),
            (edit(id, "Corrected title"), Ok(id)),
            (edit(id, "Late correction"), Err(Failure::Conflict)),
        ] {
            let Event::Edited(result) = submit(command)? else {
                return Err("missing edit response".into());
            };
            assert_eq!(result, expected);
        }
        let Event::Searched {
            result: Ok(BrowsePage { page: saved, .. }),
            ..
        } = submit(search(true, "alpha"))?
        else {
            return Err("citation key search failed".into());
        };
        assert_eq!(saved.total, 1);
        assert_eq!(saved.records[0].id, id);
        assert_eq!(saved.records[0].bibliography.title, "Corrected title");
        worker.shutdown().map_err(|_| "shutdown failed")?;
        Ok(())
    }

    #[test]
    fn bulk_assignment_and_removal_are_visible_in_the_renamed_collection() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (worker, events) = Worker::start(dir.path().join("library.sqlite"))?;
        let submit = submitter(&worker, &events);
        let (Event::Registered(Ok(a)), Event::Registered(Ok(b))) =
            (submit(register("alpha"))?, submit(register("beta"))?)
        else {
            return Err("registration failed".into());
        };
        let Event::LabelSaved(Ok(original)) = submit(Command::CreateLabel {
            kind: LabelKind::Collection,
            name: "Reading".into(),
        })?
        else {
            return Err("collection creation failed".into());
        };
        let label = original.id;
        let browse = || -> TestResult<BrowsePage> {
            let Event::Searched {
                generation: 9,
                result: Ok(page),
            } = submit(Command::Search(Query {
                key_mode: false,
                term: "pilot".into(),
                label: Some(label),
                sort: SearchSort::Registration,
                offset: 0,
                limit: 2,
                generation: 9,
            }))?
            else {
                return Err("collection query failed".into());
            };
            Ok(page)
        };
        let change = |ids, assigned| {
            submit(Command::SetMembership {
                label,
                ids,
                assigned,
            })
        };
        assert!(matches!(
            change(vec![a, b], true)?,
            Event::MembershipSet(Ok(()))
        ));
        assert_eq!(browse()?.page.total, 2);
        assert!(matches!(
            change(vec![a], false)?,
            Event::MembershipSet(Ok(()))
        ));
        let Event::LabelSaved(Ok(renamed)) = submit(Command::RenameLabel {
            original,
            name: "Reviewed".into(),
        })?
        else {
            return Err("collection rename failed".into());
        };
        assert_eq!(renamed.id, label);
        assert_eq!(renamed.name, "Reviewed");
        let result = browse()?;
        assert_eq!(result.labels, [renamed]);
        assert_eq!(result.memberships, [(b, label)]);
        assert_eq!(result.page.total, 1);
        assert_eq!(result.page.records[0].id, b);
        worker.shutdown().map_err(|_| "shutdown failed")?;
        Ok(())
    }

    #[test]
    fn label_failures_return_only_the_error_category() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (worker, events) = Worker::start(dir.path().join("library.sqlite"))?;
        let submit = submitter(&worker, &events);
        let create = |name: &str| {
            submit(Command::CreateLabel {
                kind: LabelKind::Tag,
                name: name.into(),
            })
        };
        assert!(matches!(
            create(" ")?,
            Event::LabelSaved(Err(Failure::InvalidName))
        ));
        let Event::LabelSaved(Ok(tag)) = create("priority")? else {
            return Err("tag creation failed".into());
        };
        assert!(matches!(
            create("priority")?,
            Event::LabelSaved(Err(Failure::DuplicateName))
        ));
        let rename = |name: &str| {
            submit(Command::RenameLabel {
                original: tag.clone(),
                name: name.into(),
            })
        };
        assert!(matches!(rename("urgent")?, Event::LabelSaved(Ok(_))));
        assert!(matches!(
            rename("stale")?,
            Event::LabelSaved(Err(Failure::Conflict))
        ));
        assert!(matches!(
            submit(Command::SetMembership {
                label: tag.id,
                ids: vec![ReferenceId(1)],
                assigned: true,
            })?,
            Event::MembershipSet(Err(Failure::NotFound))
        ));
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
                label: None,
                sort: SearchSort::Registration,
                offset: 1,
                limit: 1,
                generation: 8,
            }))
            .map_err(|_| "queue closed")?;
        let Event::Searched {
            generation: 8,
            result: Ok(BrowsePage { page, .. }),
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
