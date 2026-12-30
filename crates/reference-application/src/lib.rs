//! Registration, editing, classification, trash and search use cases.

pub mod identifiers;
mod labels;
mod search;
mod sort;
mod trash;
mod viewport;

pub use crate::labels::{LabelError, LabelStore};
pub use crate::search::{
    BrowsePage, ReferenceSearch, SearchFilter, SearchPage, SearchRequest, SearchResults,
};
pub use crate::sort::{SearchSort, SortColumn, SortDirection};
pub use crate::trash::{TrashEntry, TrashError, TrashStore};
pub use crate::viewport::{ListIndex, ListPdf, ListRow, ListScope, ListStore, PdfFilter};

use reference_domain::{Bibliography, CitationKey, Reference, ReferenceId};
use thiserror::Error;

/// Persistence boundary for a single library.
pub trait ReferenceStore {
    /// Failure reported by the persistence implementation.
    type Error: std::error::Error + 'static;

    /// Save one complete work atomically. A key conflict returns `None` without changes.
    fn insert(
        &mut self,
        key: &CitationKey,
        work: &Bibliography,
    ) -> Result<Option<ReferenceId>, Self::Error>;

    /// Read all active references in registration order.
    fn list(&self) -> Result<Vec<Reference>, Self::Error>;
}

/// Result of comparing the original record and replacing its bibliography.
pub enum EditOutcome {
    /// The replacement was committed.
    Updated,
    /// The original ID is absent or in the trash.
    NotFound,
    /// The stored record no longer matches the one the user saw.
    Conflict,
}

/// Persistence capability for correcting a saved work in place.
pub trait ReferenceEditor: ReferenceStore {
    /// Atomically compare the full original and replace only its descriptive fields.
    fn replace(
        &mut self,
        original: &Reference,
        work: &Bibliography,
    ) -> Result<EditOutcome, Self::Error>;
}

/// Reason why an edit did not complete.
#[derive(Debug, Error)]
pub enum EditError<E> {
    /// The new title is blank.
    #[error("a title is required")]
    InvalidTitle,
    /// The selected record is missing or in the trash.
    #[error("reference not found")]
    NotFound,
    /// Another writer changed this record since it was opened.
    #[error("reference changed since editing began")]
    Conflict,
    /// The store could not commit the edit.
    #[error("could not edit reference")]
    Storage(#[source] E),
}

/// Reason why registration did not complete.
#[derive(Debug, Error)]
pub enum RegistrationError<E> {
    /// The supplied key is empty or contains whitespace or controls.
    #[error("invalid citation key")]
    InvalidCitationKey,
    /// The key identifies an existing or permanently deleted reference.
    #[error("citation key already in use")]
    DuplicateCitationKey,
    /// The store could not commit the work.
    #[error("could not save reference")]
    Storage(#[source] E),
}

/// Application entry point for a local library.
pub struct Library<S>(S);

impl<S: ReferenceEditor> Library<S> {
    /// Save a correction without changing the original ID or citation key.
    pub fn edit(
        &mut self,
        original: &Reference,
        work: &Bibliography,
    ) -> Result<(), EditError<S::Error>> {
        if work.title.trim().is_empty() {
            return Err(EditError::InvalidTitle);
        }
        match self.0.replace(original, work).map_err(EditError::Storage)? {
            EditOutcome::Updated => Ok(()),
            EditOutcome::NotFound => Err(EditError::NotFound),
            EditOutcome::Conflict => Err(EditError::Conflict),
        }
    }
}

impl<S: ReferenceStore> Library<S> {
    /// Use the supplied store for this library.
    pub fn new(store: S) -> Self {
        Self(store)
    }

    /// Register one work without merging works by author or publication year.
    pub fn register(
        &mut self,
        key: &str,
        work: &Bibliography,
    ) -> Result<ReferenceId, RegistrationError<S::Error>> {
        let key = CitationKey::new(key).ok_or(RegistrationError::InvalidCitationKey)?;
        self.0
            .insert(&key, work)
            .map_err(RegistrationError::Storage)?
            .ok_or(RegistrationError::DuplicateCitationKey)
    }

    /// List active works in registration order.
    pub fn list(&self) -> Result<Vec<Reference>, S::Error> {
        self.0.list()
    }
}
