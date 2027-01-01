mod queue;

use std::path::{Path, PathBuf};
use std::thread::{self, JoinHandle};

use crate::contracts::{KeyCopy, ProjectCopy, PublishRequest};
pub(crate) use crate::contracts::{Query, Scope, SearchField};
use reference_application::{
    EditError, LabelError, Library, ListChunk, ListIndex, ListScope, RegistrationError, TrashEntry,
    TrashError,
};
use reference_domain::{Bibliography, Label, LabelId, LabelKind, Reference, ReferenceId};
use reference_storage::{SqliteStore, StorageError};

#[cfg(test)]
use reference_application::{BrowsePage, PdfFilter, SearchFilter, SearchSort};

/// Owned inputs that can leave the UI thread.
pub(crate) enum Command {
    Register {
        key: String,
        work: Bibliography,
        key_template: String,
    },
    Edit {
        original: Box<Reference>,
        label: String,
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
    MoveToTrash(Vec<ReferenceId>),
    Restore(Vec<TrashEntry>),
    DeletePermanently(Vec<TrashEntry>),
    Index(Query),
    Rows {
        generation: u64,
        start: usize,
        ids: Vec<ReferenceId>,
        trash: bool,
    },
    Detail {
        generation: u64,
        id: ReferenceId,
    },
    Keys(KeyCopy),
    Publish(ProjectCopy),
    #[cfg(test)]
    Search(Query),
}

/// Only error categories cross the worker boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    DuplicateKey,
    InvalidKey,
    InvalidTitle,
    InvalidName,
    DuplicateName,
    NotFound,
    Conflict,
    Busy,
    Backup,
    EditedPdf,
    Storage,
}

impl Failure {
    /// Distinguish SQLite lock contention from other storage failures.
    pub(crate) fn message(self, fallback: &'static str) -> &'static str {
        match self {
            Self::Busy => "database-busy",
            Self::Backup => "backup-failed",
            Self::EditedPdf => "recovery36-edited-pdf",
            _ => fallback,
        }
    }
}

impl From<StorageError> for Failure {
    fn from(error: StorageError) -> Self {
        if matches!(error, StorageError::AttachmentHashMismatch) {
            Self::EditedPdf
        } else if error.is_busy() {
            Self::Busy
        } else {
            Self::Storage
        }
    }
}

impl From<LabelError<StorageError>> for Failure {
    fn from(error: LabelError<StorageError>) -> Self {
        match error {
            LabelError::InvalidName => Self::InvalidName,
            LabelError::DuplicateName => Self::DuplicateName,
            LabelError::NotFound => Self::NotFound,
            LabelError::Conflict => Self::Conflict,
            LabelError::Storage(error) => error.into(),
        }
    }
}

impl From<TrashError<StorageError>> for Failure {
    fn from(error: TrashError<StorageError>) -> Self {
        match error {
            TrashError::Conflict => Self::Conflict,
            TrashError::Storage(error) => error.into(),
        }
    }
}

/// Search failures carry the request generation so stale errors can be discarded.
pub(crate) enum Event<Publication = ()> {
    Registered(Result<ReferenceId, Failure>),
    Edited(Result<ReferenceId, Failure>),
    LabelSaved(Result<Label, Failure>),
    MembershipSet(Result<(), Failure>),
    TrashChanged(Result<(), Failure>),
    Cleanup(Result<usize, Failure>),
    Index {
        generation: u64,
        result: Result<ListIndex, Failure>,
    },
    Rows {
        generation: u64,
        start: usize,
        result: Result<ListChunk, Failure>,
    },
    Detail {
        generation: u64,
        id: ReferenceId,
        result: Result<Option<Box<Reference>>, Failure>,
    },
    Keys {
        request: KeyCopy,
        result: Result<Vec<String>, Failure>,
    },
    Published {
        request: ProjectCopy,
        result: Result<Publication, &'static str>,
    },
    #[cfg(test)]
    Searched {
        generation: u64,
        result: Result<BrowsePage, Failure>,
    },
    OpenFailed(Failure),
}

/// Sole sender for the database thread. Dropping it closes the request queue.
pub(crate) struct Worker {
    commands: queue::Sender,
    thread: JoinHandle<()>,
}

fn report_cleanup<P>(events: &async_channel::Sender<Event<P>>, count: Result<usize, StorageError>) {
    if !matches!(count, Ok(0)) {
        // A closed window cannot receive warnings. Its accepted writes still drain.
        let _ = events.try_send(Event::Cleanup(count.map_err(Failure::from)));
    }
}

impl Worker {
    /// Execute writes together with injected publication and backup operations
    /// on a single thread, preserving the order in which the UI submitted them.
    pub(crate) fn start<P: Send + 'static>(
        path: PathBuf,
        publish: impl Fn(&PublishRequest) -> Result<P, &'static str> + Send + 'static,
        before_delete: impl Fn(&Path) -> Result<(), Failure> + Send + 'static,
    ) -> std::io::Result<(Self, async_channel::Receiver<Event<P>>)> {
        Self::start_with(path, publish, before_delete, |path| {
            SqliteStore::open_existing(path)
        })
    }

    fn start_with<P: Send + 'static>(
        path: PathBuf,
        publish: impl Fn(&PublishRequest) -> Result<P, &'static str> + Send + 'static,
        before_delete: impl Fn(&Path) -> Result<(), Failure> + Send + 'static,
        open: impl FnOnce(&Path) -> Result<SqliteStore, StorageError> + Send + 'static,
    ) -> std::io::Result<(Self, async_channel::Receiver<Event<P>>)> {
        let (commands, requests) = queue::channel();
        let (events, receiver) = async_channel::unbounded();
        let thread = thread::Builder::new()
            .name("library".into())
            .spawn(move || {
                let store = match open(&path) {
                    Ok(store) => store,
                    Err(error) => {
                        drop(requests);
                        // The window may already have closed while opening the file.
                        let _ = events.try_send(Event::OpenFailed(error.into()));
                        return;
                    }
                };
                report_cleanup(&events, store.pending_attachment_cleanup());
                requests.interrupt_with(store.interrupt_handle());
                let mut library = Library::new(store);
                while let Some(command) = requests.receive() {
                    if events.is_closed()
                        && matches!(
                            command,
                            Command::Index(_)
                                | Command::Rows { .. }
                                | Command::Detail { .. }
                                | Command::Keys(_)
                        )
                    {
                        continue;
                    }
                    let purge = matches!(command, Command::DeletePermanently(_));
                    let event = execute(&mut library, command, &publish, || before_delete(&path));
                    if matches!(event, Event::Index { .. }) && !requests.finish_search() {
                        continue;
                    }
                    let committed = purge && matches!(event, Event::TrashChanged(Ok(())));
                    use super::committed::Commit;
                    match &event {
                        Event::Registered(Ok(id)) | Event::Edited(Ok(id)) => {
                            Commit::Paper(*id).announce(&path)
                        }
                        Event::LabelSaved(Ok(_))
                        | Event::MembershipSet(Ok(()))
                        | Event::TrashChanged(Ok(())) => Commit::Organization.announce(&path),
                        _ => {}
                    }
                    // Losing the window must not cancel queued writes.
                    let _ = events.try_send(event);
                    if committed && !events.is_closed() {
                        report_cleanup(
                            &events,
                            SqliteStore::read_pending_attachment_cleanup(&path),
                        );
                    }
                }
            })?;
        Ok((Self { commands, thread }, receiver))
    }

    /// Report a full or disconnected queue without blocking the UI.
    pub(crate) fn send(&self, command: Command) -> Result<(), Failure> {
        self.commands.try_send(command)
    }

    /// Drain accepted writes after the window closes. This waits for the thread.
    pub(crate) fn shutdown(self) -> Result<(), Failure> {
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
    // Snapshot on the worker, after older queued writes and before a purge
    // or a bulk move. A failed preflight must not apply the command.
    if (matches!(&command, Command::DeletePermanently(_))
        || matches!(&command, Command::MoveToTrash(ids) if ids.len() > 1))
        && let Err(error) = before_delete()
    {
        return Event::TrashChanged(Err(error));
    }
    match command {
        Command::Register {
            key,
            work,
            key_template,
        } => Event::Registered(
            reference_application::naming::register_labeled(library, &key, &work, &key_template)
                .map_err(|error| match error {
                    RegistrationError::DuplicateCitationKey => Failure::DuplicateKey,
                    RegistrationError::InvalidCitationKey => Failure::InvalidKey,
                    RegistrationError::InvalidTitle => Failure::InvalidTitle,
                    RegistrationError::Storage(error) => error.into(),
                }),
        ),
        Command::Edit {
            original,
            work,
            label,
        } => Event::Edited(
            library
                .edit_labeled(&original, &work, &label)
                .map(|()| original.id)
                .map_err(|error| match error {
                    EditError::NotFound => Failure::NotFound,
                    EditError::Conflict => Failure::Conflict,
                    EditError::InvalidTitle => Failure::InvalidTitle,
                    EditError::Storage(error) => error.into(),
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
        Command::MoveToTrash(ids) => {
            Event::TrashChanged(library.move_to_trash(&ids).map_err(Failure::from))
        }
        Command::Restore(entries) => {
            Event::TrashChanged(library.restore(&entries).map_err(Failure::from))
        }
        Command::DeletePermanently(entries) => Event::TrashChanged(
            library
                .delete_permanently(&entries)
                .map(|_| ())
                .map_err(Failure::from),
        ),
        Command::Index(query) => {
            let scope = match query.scope {
                Scope::All => ListScope::Active(None),
                Scope::Label(id) => ListScope::Active(Some(id)),
                Scope::Trash => ListScope::Trash,
            };
            Event::Index {
                generation: query.generation,
                result: library
                    .filtered_list_index(query.request(), scope, query.pdf)
                    .map_err(Failure::from),
            }
        }
        Command::Rows {
            generation,
            start,
            ids,
            trash,
        } => Event::Rows {
            generation,
            start,
            result: library.versioned_rows(&ids, trash).map_err(Failure::from),
        },
        Command::Detail { generation, id } => Event::Detail {
            generation,
            id,
            result: library
                .detail(id)
                .map(|item| item.map(Box::new))
                .map_err(Failure::from),
        },
        Command::Publish(request) => Event::Published {
            result: publish(&request.publication),
            request,
        },
        Command::Keys(request) => Event::Keys {
            result: library.list_keys(&request.ids).map_err(Failure::from),
            request,
        },
        #[cfg(test)]
        Command::Search(query) => {
            let request = query.request();
            let result = match query.scope {
                Scope::All => library.browse(request, None),
                Scope::Label(id) => library.browse(request, Some(id)),
                Scope::Trash => library.browse_trash(request),
            }
            .map_err(Failure::from);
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
    use reference_domain::{Author, ReferenceKind};

    type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

    #[test]
    fn publication_and_backup_hooks_run_in_order_on_the_worker() -> TestResult {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        drop(SqliteStore::open(&db)?);
        let expected = db.clone();
        let caller = std::thread::current().id();
        let (worker, events) = Worker::start(
            db.clone(),
            move |request| {
                assert_ne!(std::thread::current().id(), caller);
                assert_eq!(request.target, "Report");
                assert_eq!(request.ids, [ReferenceId(7)]);
                assert_eq!(request.locator.as_deref(), Some("p. 4"));
                Ok(42u32)
            },
            move |path| {
                assert_ne!(std::thread::current().id(), caller);
                assert_eq!(path, expected);
                Err(Failure::Backup)
            },
        )?;
        let mut copies = crate::contracts::Copies::default();
        let request = ProjectCopy {
            publication: PublishRequest {
                db,
                target: "Report".into(),
                ids: vec![ReferenceId(7)],
                locator: Some("p. 4".into()),
            },
            selection: vec![ReferenceId(3)],
            generation: 5,
            ticket: copies.start(),
        };
        worker
            .send(Command::Publish(request))
            .map_err(|_| "copy refused")?;
        worker
            .send(Command::MoveToTrash(vec![ReferenceId(1), ReferenceId(2)]))
            .map_err(|_| "move refused")?;
        worker.shutdown().map_err(|_| "worker failed")?;
        let Event::Published {
            request,
            result: Ok(42),
        } = events.recv_blocking()?
        else {
            return Err("missing publication reply".into());
        };
        assert!(request.current(&copies, 5, &[ReferenceId(3)], Some("Report")));
        assert!(matches!(
            events.recv_blocking()?,
            Event::TrashChanged(Err(Failure::Backup))
        ));
        Ok(())
    }

    fn no_publish(_: &PublishRequest) -> Result<(), &'static str> {
        Err("unexpected publication")
    }

    fn start_test(path: PathBuf) -> std::io::Result<(Worker, async_channel::Receiver<Event>)> {
        Worker::start(path, no_publish, |_| Ok(()))
    }

    #[test]
    fn queued_searches_collapse_in_place_without_losing_or_reordering_writes() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite3");
        drop(SqliteStore::open(&path)?);
        let (gate, blocked) = std::sync::mpsc::channel::<()>();
        let (worker, events) = Worker::start_with(
            path.clone(),
            no_publish,
            |_| Ok(()),
            move |path| {
                let _ = blocked.recv();
                SqliteStore::open_existing(path)
            },
        )?;
        for generation in 0..100 {
            if matches!(generation, 10 | 14) {
                worker
                    .send(register(if generation == 10 { "first" } else { "second" }))
                    .map_err(|_| "write queue full")?;
            }
            worker
                .send(Command::Index(Query {
                    generation,
                    ..query(SearchField::Title, "pilot")
                }))
                .map_err(|_| "search queue full")?;
        }
        worker
            .send(register("after"))
            .map_err(|_| "final write refused")?;
        gate.send(())?;
        worker.shutdown().map_err(|_| "shutdown failed")?;
        let Event::Registered(Ok(a)) = events.recv_blocking()? else {
            return Err("first write missing".into());
        };
        let Event::Registered(Ok(b)) = events.recv_blocking()? else {
            return Err("second write missing".into());
        };
        let Event::Index {
            generation: 99,
            result: Ok(index),
        } = events.recv_blocking()?
        else {
            return Err("latest search missing".into());
        };
        assert_eq!(index.ids, [a, b]);
        assert!(matches!(events.recv_blocking()?, Event::Registered(Ok(_))));
        assert!(events.recv_blocking().is_err());
        let records = Library::new(SqliteStore::open_existing(path)?).list()?;
        assert_eq!(
            records
                .iter()
                .map(|r| r.citation_key.as_str())
                .collect::<Vec<_>>(),
            ["first", "second", "after"]
        );
        Ok(())
    }

    #[test]
    fn only_superseded_active_searches_are_interrupted() -> TestResult {
        let (commands, requests) = queue::channel();
        let (interrupt, fired) = std::sync::mpsc::channel();
        requests.interrupt_with(move || {
            let _ = interrupt.send(());
        });
        let index = || Command::Index(query(SearchField::Title, "pilot"));
        let send = |command| commands.try_send(command).map_err(|_| "queue closed");

        send(index())?;
        assert!(matches!(requests.receive(), Some(Command::Index(_))));
        send(register("first"))?;
        assert!(fired.try_recv().is_err());
        send(index())?;
        assert!(fired.try_recv().is_ok());
        assert!(!requests.finish_search());
        assert!(matches!(requests.receive(), Some(Command::Register { .. })));
        send(index())?;
        assert!(fired.try_recv().is_err());
        assert!(matches!(requests.receive(), Some(Command::Index(_))));
        assert!(requests.finish_search());

        for i in 0..16 {
            send(register(&format!("work{i}")))?;
        }
        assert_eq!(
            commands.try_send(register("refused")),
            Err(Failure::Storage)
        );
        send(index())?;
        send(index())?;
        drop(commands);
        for i in 0..16 {
            assert!(
                matches!(requests.receive(), Some(Command::Register { key, .. }) if key == format!("work{i}"))
            );
        }
        assert!(matches!(requests.receive(), Some(Command::Index(_))));
        assert!(requests.finish_search());
        assert!(requests.receive().is_none());
        Ok(())
    }

    #[test]
    fn opening_a_missing_library_does_not_create_it() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("missing.sqlite3");
        let (worker, events) = start_test(path.clone())?;
        worker.shutdown().map_err(|_| "worker failed")?;
        assert!(!path.try_exists()?);
        assert!(matches!(
            events.recv_blocking()?,
            Event::OpenFailed(Failure::Storage)
        ));
        Ok(())
    }

    #[test]
    fn generated_keys_and_failed_backup_guards_apply_to_writes_in_order() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite3");
        let mut library = Library::new(SqliteStore::open(&path)?);
        let blocked = || Err(Failure::Backup);
        let Event::Registered(Ok(a)) = execute(&mut library, register(""), no_publish, blocked)
        else {
            return Err("automatic key failed".into());
        };
        let Event::Registered(Ok(b)) = execute(&mut library, register(""), no_publish, blocked)
        else {
            return Err("key collision failed".into());
        };
        let items = library.list()?;
        assert_eq!(items[0].citation_key.as_str(), "Research-Group-2024");
        assert_eq!(items[1].citation_key.as_str(), "Research-Group-2024-2");
        assert!(matches!(
            execute(
                &mut library,
                Command::MoveToTrash(vec![a, b]),
                no_publish,
                blocked
            ),
            Event::TrashChanged(Err(Failure::Backup))
        ));
        assert_eq!(library.list()?, items);
        assert!(matches!(
            execute(
                &mut library,
                Command::MoveToTrash(vec![a]),
                no_publish,
                blocked
            ),
            Event::TrashChanged(Ok(()))
        ));
        let purge = || Command::DeletePermanently(vec![TrashEntry { work_id: a, id: 1 }]);
        assert!(matches!(
            execute(&mut library, purge(), no_publish, blocked),
            Event::TrashChanged(Err(Failure::Backup))
        ));
        assert!(matches!(
            execute(&mut library, purge(), no_publish, || Ok(())),
            Event::TrashChanged(Ok(()))
        ));
        assert_eq!(Failure::Backup.message("action-failed"), "backup-failed");
        Ok(())
    }

    #[test]
    fn validation_failures_are_never_reported_as_lock_contention() {
        let error = reference_storage::StorageError::InvalidField("query");
        assert_eq!(Failure::from(error), Failure::Storage);
        assert_eq!(Failure::Busy.message("action-failed"), "database-busy");
        assert_eq!(Failure::Storage.message("action-failed"), "action-failed");
    }

    fn submitter<'a>(
        worker: &'a Worker,
        events: &'a async_channel::Receiver<Event>,
    ) -> impl Fn(Command) -> TestResult<Event> + Copy + 'a {
        move |command| {
            worker.send(command).map_err(|_| "queue closed")?;
            Ok(events.recv_blocking()?)
        }
    }

    fn start_new(path: PathBuf) -> TestResult<(Worker, async_channel::Receiver<Event>)> {
        drop(SqliteStore::open(&path)?);
        Ok(start_test(path)?)
    }

    fn register(key: &str) -> Command {
        Command::Register {
            key: key.into(),
            key_template: "{author}-{year}".into(),
            work: Bibliography {
                kind: ReferenceKind::Report,
                title: "A pilot study".into(),
                authors: vec![Author::Organization("Research Group".into())],
                year: Some(2024),
                container_title: Some("Pilot Journal".into()),
                doi: Some("10.1234/Example".into()),
                pmid: Some("12345678".into()),
                abstract_text: Some("Observed improvement".into()),
                metadata: Vec::new(),
            },
        }
    }

    fn query(field: SearchField, term: &str) -> Query {
        Query {
            field,
            term: term.into(),
            scope: Scope::All,
            pdf: PdfFilter::All,
            sort: SearchSort::Registration,
            offset: 0,
            limit: 1,
            generation: 7,
        }
    }

    fn browse(
        submit: impl Fn(Command) -> TestResult<Event>,
        scope: Scope,
    ) -> TestResult<BrowsePage> {
        let Event::Searched {
            generation: 9,
            result: Ok(page),
        } = submit(Command::Search(Query {
            scope,
            limit: 2,
            generation: 9,
            ..query(SearchField::Title, "pilot")
        }))?
        else {
            return Err("scope query failed".into());
        };
        Ok(page)
    }

    #[test]
    fn every_field_preserves_the_literal_term_and_clears_to_unfiltered() {
        let term = " Mixed-Case ";
        for (field, expected) in [
            (SearchField::Title, SearchFilter::TitleContains(term)),
            (SearchField::Advanced, SearchFilter::Advanced(term)),
            (SearchField::Author, SearchFilter::AuthorContains(term)),
            (
                SearchField::Container,
                SearchFilter::ContainerContains(term),
            ),
            (SearchField::Year, SearchFilter::Year(term)),
            (SearchField::Doi, SearchFilter::Doi(term)),
            (SearchField::Pmid, SearchFilter::Pmid(term)),
            (SearchField::Abstract, SearchFilter::AbstractContains(term)),
            (SearchField::Tag, SearchFilter::TagContains(term)),
            (SearchField::CitationKey, SearchFilter::CitationKey(term)),
        ] {
            assert_eq!(query(field, term).request().filter, expected);
            assert_eq!(
                query(field, "").request().filter,
                SearchFilter::TitleContains("")
            );
        }
    }

    #[test]
    fn pdf_filter_reloads_after_an_attachment_change_without_rewriting_the_query() -> TestResult {
        use reference_storage::{AttachmentMode, AttachmentRole};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite");
        let (worker, events) = start_new(path.clone())?;
        let submit = submitter(&worker, &events);
        let Event::Registered(Ok(id)) = submit(register("alpha"))? else {
            return Err("registration failed".into());
        };
        let mut request = query(SearchField::Author, "group");
        request.pdf = PdfFilter::Without;
        let ids = |q: &Query| -> TestResult<Vec<ReferenceId>> {
            let Event::Index {
                generation,
                result: Ok(index),
            } = submit(Command::Index(q.clone()))?
            else {
                return Err("index failed".into());
            };
            assert_eq!(generation, q.generation);
            Ok(index.ids)
        };
        assert_eq!(ids(&request)?, [id]);
        let pdf = dir.path().join("study.pdf");
        std::fs::write(&pdf, b"%PDF-1.7\n")?;
        SqliteStore::open(&path)?.attach(
            id,
            pdf,
            AttachmentRole::Main,
            AttachmentMode::External,
        )?;
        request.generation += 1;
        assert!(ids(&request)?.is_empty());
        request.pdf = PdfFilter::With;
        assert_eq!(ids(&request)?, [id]);
        request.term = "different".into();
        assert!(ids(&request)?.is_empty());
        request.term.clear();
        assert_eq!(ids(&request)?, [id]);
        worker.shutdown().map_err(|_| "shutdown failed")?;
        Ok(())
    }

    #[test]
    fn field_search_respects_the_selected_tag_and_trash() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (worker, events) = start_new(dir.path().join("library.sqlite"))?;
        let submit = submitter(&worker, &events);
        let (Event::Registered(Ok(id)), Event::Registered(Ok(_))) =
            (submit(register("alpha"))?, submit(register("beta"))?)
        else {
            return Err("registration failed".into());
        };
        let Event::LabelSaved(Ok(tag)) = submit(Command::CreateLabel {
            kind: LabelKind::Tag,
            name: "Priority".into(),
        })?
        else {
            return Err("tag creation failed".into());
        };
        assert!(matches!(
            submit(Command::SetMembership {
                label: tag.id,
                ids: vec![id],
                assigned: true,
            })?,
            Event::MembershipSet(Ok(()))
        ));
        let matches = |scope, field, term| -> TestResult<u64> {
            let Event::Searched {
                result: Ok(data), ..
            } = submit(Command::Search(Query {
                scope,
                ..query(field, term)
            }))?
            else {
                return Err("search failed".into());
            };
            Ok(data.page.total)
        };
        let tagged = Scope::Label(tag.id);
        assert_eq!(matches(Scope::All, SearchField::Author, "group")?, 2);
        for (field, term) in [
            (SearchField::Author, "group"),
            (SearchField::Container, "Journal"),
            (SearchField::Year, "2024"),
            (SearchField::Doi, "10.1234/Example"),
            (SearchField::Pmid, "12345678"),
            (SearchField::Abstract, "improve"),
            (SearchField::Tag, "rior"),
        ] {
            assert_eq!(matches(tagged, field, term)?, 1, "{field:?}");
        }
        assert_eq!(matches(tagged, SearchField::Pmid, "1234")?, 0);
        assert_eq!(matches(tagged, SearchField::Pmid, "")?, 1);
        assert!(matches!(
            submit(Command::MoveToTrash(vec![id]))?,
            Event::TrashChanged(Ok(()))
        ));
        assert_eq!(matches(tagged, SearchField::Abstract, "improve")?, 0);
        assert_eq!(matches(Scope::Trash, SearchField::Abstract, "improve")?, 1);
        worker.shutdown().map_err(|_| "shutdown failed")?;
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn pending_cleanup_warns_after_committed_purge_and_again_until_retried() -> TestResult {
        use reference_storage::{AttachmentMode, AttachmentRole};
        use std::{fs, os::unix::fs::PermissionsExt};

        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite");
        let (worker, events) = start_new(path.clone())?;
        let submit = submitter(&worker, &events);
        let Event::Registered(Ok(id)) = submit(register("alpha"))? else {
            return Err("registration failed".into());
        };
        let pdf = dir.path().join("paper.pdf");
        fs::write(&pdf, b"%PDF-1.7\n")?;
        let copy = SqliteStore::open_existing(&path)?.attach(
            id,
            pdf,
            AttachmentRole::Main,
            AttachmentMode::Managed,
        )?;
        assert!(matches!(
            submit(Command::MoveToTrash(vec![id]))?,
            Event::TrashChanged(Ok(()))
        ));
        let entries = browse(submit, Scope::Trash)?.trash_entries;
        let folder = copy.path.parent().ok_or("missing folder")?;
        let writable = fs::metadata(folder)?.permissions();
        fs::set_permissions(folder, fs::Permissions::from_mode(0o555))?;
        let result = (|| -> TestResult<_> {
            let purge = submitter(&worker, &events)(Command::DeletePermanently(entries))?;
            worker.shutdown().map_err(|_| "shutdown failed")?;
            let (retry, warnings) = start_test(path.clone())?;
            retry.shutdown().map_err(|_| "shutdown failed")?;
            Ok((purge, warnings))
        })();
        fs::set_permissions(folder, writable)?;
        let (purge, warnings) = result?;
        assert!(matches!(purge, Event::TrashChanged(Ok(()))));
        assert!(copy.path.try_exists()?);
        assert!(matches!(events.try_recv(), Ok(Event::Cleanup(Ok(1)))));
        assert!(matches!(warnings.try_recv(), Ok(Event::Cleanup(Ok(1)))));
        let (clean, events) = start_test(path)?;
        clean.shutdown().map_err(|_| "shutdown failed")?;
        assert!(events.is_empty());
        assert!(!copy.path.try_exists()?);
        Ok(())
    }

    #[test]
    fn failed_registrations_do_not_interrupt_search_or_restart() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite");
        let (worker, events) = start_new(path.clone())?;
        worker.send(register("alpha")).map_err(|_| "queue closed")?;
        let Event::Registered(Ok(id)) = events.recv_blocking()? else {
            return Err("registration failed".into());
        };
        for (key, failure) in [("a\nb", Failure::InvalidKey), (" ", Failure::InvalidKey)] {
            worker.send(register(key)).map_err(|_| "queue closed")?;
            assert!(matches!(events.recv_blocking()?, Event::Registered(Err(e)) if e == failure));
        }
        worker
            .send(Command::Search(query(SearchField::Title, "PILOT")))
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

        let (worker, events) = start_test(path)?;
        worker
            .send(Command::Search(query(SearchField::CitationKey, "alpha")))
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
        let (worker, events) = start_new(dir.path().join("library.sqlite"))?;
        let submit = submitter(&worker, &events);
        let Event::Registered(Ok(id)) = submit(register("alpha"))? else {
            return Err("registration failed".into());
        };
        let Event::Searched {
            result: Ok(BrowsePage { page, .. }),
            ..
        } = submit(Command::Search(query(SearchField::Title, "pilot")))?
        else {
            return Err("title search failed".into());
        };
        let original = page.records.into_iter().next().ok_or("missing work")?;
        let edit = |id, title: &str| {
            let mut snapshot = original.clone();
            snapshot.id = id;
            Command::Edit {
                label: snapshot.citation_key.label().into(),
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
        } = submit(Command::Search(query(SearchField::CitationKey, "alpha")))?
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
        let (worker, events) = start_new(dir.path().join("library.sqlite"))?;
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
        assert_eq!(browse(submit, Scope::Label(label))?.page.total, 2);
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
        let result = browse(submit, Scope::Label(label))?;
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
        let (worker, events) = start_new(dir.path().join("library.sqlite"))?;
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
    fn trash_survives_restart_and_stale_entries_cannot_delete_restored_works() -> TestResult {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite");
        let (worker, events) = start_new(path.clone())?;
        let submit = submitter(&worker, &events);
        let Event::Registered(Ok(id)) = submit(register("alpha"))? else {
            return Err("registration failed".into());
        };
        let original = browse(submit, Scope::All)?;
        assert!(original.trash_entries.is_empty());
        assert!(matches!(
            submit(Command::MoveToTrash(vec![id]))?,
            Event::TrashChanged(Ok(()))
        ));
        assert_eq!(browse(submit, Scope::All)?.page.total, 0);
        let trashed = browse(submit, Scope::Trash)?;
        assert_eq!(trashed.page, original.page);
        let [entry] = trashed.trash_entries.as_slice() else {
            return Err("expected one trash entry".into());
        };
        assert_eq!(entry.work_id, id);
        worker.shutdown().map_err(|_| "shutdown failed")?;

        let (worker, events) = start_test(path)?;
        let submit = submitter(&worker, &events);
        assert_eq!(browse(submit, Scope::Trash)?, trashed);
        assert!(matches!(
            submit(Command::Restore(vec![*entry]))?,
            Event::TrashChanged(Ok(()))
        ));
        assert_eq!(browse(submit, Scope::All)?, original);
        assert!(matches!(
            submit(Command::MoveToTrash(vec![id]))?,
            Event::TrashChanged(Ok(()))
        ));
        assert!(matches!(
            submit(Command::DeletePermanently(vec![*entry]))?,
            Event::TrashChanged(Err(Failure::Conflict))
        ));
        let current = browse(submit, Scope::Trash)?;
        assert!(matches!(
            submit(Command::DeletePermanently(current.trash_entries))?,
            Event::TrashChanged(Ok(()))
        ));
        for scope in [Scope::Trash, Scope::All] {
            assert_eq!(browse(submit, scope)?.page.total, 0);
        }
        worker.shutdown().map_err(|_| "shutdown failed")?;
        Ok(())
    }

    #[test]
    fn clearing_the_key_filter_restores_the_requested_page_and_total() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (worker, events) = start_new(dir.path().join("library.sqlite"))?;
        for key in ["first", "second"] {
            worker.send(register(key)).map_err(|_| "queue closed")?;
            assert!(matches!(events.recv_blocking()?, Event::Registered(Ok(_))));
        }
        worker
            .send(Command::Search(Query {
                offset: 1,
                generation: 8,
                ..query(SearchField::CitationKey, "")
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
        let (worker, events) = start_new(path.clone())?;
        let changes = crate::config::changes::subscribe(&path);
        drop(events);
        for key in ["alpha", "beta"] {
            worker.send(register(key)).map_err(|_| "queue closed")?;
        }
        worker.shutdown().map_err(|_| "shutdown failed")?;
        assert_eq!(changes.take().papers.len(), 2);
        let library = Library::new(SqliteStore::open(path)?);
        assert_eq!(library.list()?.len(), 2);
        Ok(())
    }

    #[test]
    fn open_failure_reports_no_path_and_closes_the_queue() -> TestResult {
        let dir = tempfile::tempdir()?;
        let (worker, events) = start_test(dir.path().to_owned())?;
        assert!(matches!(
            events.recv_blocking()?,
            Event::OpenFailed(Failure::Storage)
        ));
        assert!(events.recv_blocking().is_err());
        assert_eq!(worker.send(register("alpha")), Err(Failure::Storage));
        Ok(())
    }
}
