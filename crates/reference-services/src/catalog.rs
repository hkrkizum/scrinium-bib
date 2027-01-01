//! Command dispatcher shared by queued and synchronous callers.
use crate::contracts::{KeyCopy, ProjectCopy, PublishRequest, Query, Scope};
use reference_application::{
    BrowsePage, LabelStore, ListStore, ReferenceEditor, ReferenceRegistration, ReferenceSearch,
    TrashStore,
};
use reference_application::{
    EditError, LabelError, Library, ListChunk, ListIndex, ListScope, RegistrationError, TrashEntry,
    TrashError,
};
use reference_domain::{Bibliography, Label, LabelId, LabelKind, Reference, ReferenceId};
/// Owned inputs that can leave the UI thread.
pub enum Command {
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

    Search(Query),
}

/// Only error categories cross the worker boundary.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Failure {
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
    pub fn message(self, fallback: &'static str) -> &'static str {
        match self {
            Self::Busy => "database-busy",
            Self::Backup => "backup-failed",
            Self::EditedPdf => "recovery36-edited-pdf",
            _ => fallback,
        }
    }
}

fn label_error<E>(error: LabelError<E>, classify: impl FnOnce(E) -> Failure) -> Failure {
    match error {
        LabelError::InvalidName => Failure::InvalidName,
        LabelError::DuplicateName => Failure::DuplicateName,
        LabelError::NotFound => Failure::NotFound,
        LabelError::Conflict => Failure::Conflict,
        LabelError::Storage(error) => classify(error),
    }
}
fn trash<E>(error: TrashError<E>, classify: impl FnOnce(E) -> Failure) -> Failure {
    match error {
        TrashError::Conflict => Failure::Conflict,
        TrashError::Storage(error) => classify(error),
    }
}
/// Search failures carry the request generation so stale errors can be discarded.
pub enum Event<Publication = ()> {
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

    Searched {
        generation: u64,
        result: Result<BrowsePage, Failure>,
    },
    OpenFailed(Failure),
}

/// Register using the same naming rules for explicit and generated labels.
pub fn register<S: ReferenceRegistration>(
    library: &mut Library<S>,
    key: &str,
    work: &Bibliography,
    template: &str,
    classify: impl FnOnce(S::Error) -> Failure,
) -> Result<ReferenceId, Failure> {
    reference_application::naming::register_labeled(library, key, work, template).map_err(|error| {
        match error {
            RegistrationError::DuplicateCitationKey => Failure::DuplicateKey,
            RegistrationError::InvalidCitationKey => Failure::InvalidKey,
            RegistrationError::InvalidTitle => Failure::InvalidTitle,
            RegistrationError::Storage(error) => classify(error),
        }
    })
}

/// Compare against the selected snapshot, returning its stable identity only after commit.
pub fn revise<S: ReferenceEditor>(
    library: &mut Library<S>,
    original: &Reference,
    work: &Bibliography,
    label: &str,
) -> Result<ReferenceId, EditError<S::Error>> {
    library
        .edit_labeled(original, work, label)
        .map(|()| original.id)
}

/// Run an operation with the caller's repository, publication, and backup policies.
pub fn execute<P, S, E>(
    library: &mut Library<S>,
    command: Command,
    publish: impl FnOnce(&PublishRequest) -> Result<P, &'static str>,
    before_delete: impl FnOnce() -> Result<(), Failure>,
    classify: impl Fn(E) -> Failure + Copy,
) -> Event<P>
where
    E: std::error::Error + 'static,
    S: ReferenceRegistration<Error = E>
        + ReferenceEditor<Error = E>
        + LabelStore<Error = E>
        + TrashStore<Error = E>
        + ListStore<Error = E>
        + ReferenceSearch<Error = E>,
{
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
        } => Event::Registered(register(library, &key, &work, &key_template, classify)),
        Command::Edit {
            original,
            work,
            label,
        } => Event::Edited(revise(library, &original, &work, &label).map_err(
            |error| match error {
                EditError::NotFound => Failure::NotFound,
                EditError::Conflict => Failure::Conflict,
                EditError::InvalidTitle => Failure::InvalidTitle,
                EditError::Storage(error) => classify(error),
            },
        )),
        Command::CreateLabel { kind, name } => Event::LabelSaved(
            library
                .create_label(kind, &name)
                .map_err(|e| label_error(e, classify)),
        ),
        Command::RenameLabel { original, name } => Event::LabelSaved(
            library
                .rename_label(&original, &name)
                .map_err(|e| label_error(e, classify)),
        ),
        Command::SetMembership {
            label,
            ids,
            assigned,
        } => Event::MembershipSet(
            library
                .set_membership(label, &ids, assigned)
                .map_err(|e| label_error(e, classify)),
        ),
        Command::MoveToTrash(ids) => {
            Event::TrashChanged(library.move_to_trash(&ids).map_err(|e| trash(e, classify)))
        }
        Command::Restore(entries) => {
            Event::TrashChanged(library.restore(&entries).map_err(|e| trash(e, classify)))
        }
        Command::DeletePermanently(entries) => Event::TrashChanged(
            library
                .delete_permanently(&entries)
                .map(|_| ())
                .map_err(|e| trash(e, classify)),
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
                    .map_err(classify),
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
            result: library.versioned_rows(&ids, trash).map_err(classify),
        },
        Command::Detail { generation, id } => Event::Detail {
            generation,
            id,
            result: library
                .detail(id)
                .map(|item| item.map(Box::new))
                .map_err(classify),
        },
        Command::Publish(request) => Event::Published {
            result: publish(&request.publication),
            request,
        },
        Command::Keys(request) => Event::Keys {
            result: library.list_keys(&request.ids).map_err(classify),
            request,
        },

        Command::Search(query) => {
            let request = query.request();
            let result = match query.scope {
                Scope::All => library.browse(request, None),
                Scope::Label(id) => library.browse(request, Some(id)),
                Scope::Trash => library.browse_trash(request),
            }
            .map_err(classify);
            Event::Searched {
                generation: query.generation,
                result,
            }
        }
    }
}
