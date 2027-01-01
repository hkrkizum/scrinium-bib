//! Storage contracts, registration and editing for any library implementation.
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
        label: &str,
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
    /// The title is blank or contains only whitespace.
    #[error("a title is required")]
    InvalidTitle,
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
pub struct Library<S>(pub(crate) S);

impl<S: ReferenceEditor> Library<S> {
    /// Save a correction without changing the original ID or citation key.
    pub fn edit(
        &mut self,
        original: &Reference,
        work: &Bibliography,
    ) -> Result<(), EditError<S::Error>> {
        self.edit_labeled(original, work, original.citation_key.label())
    }

    /// Save a label and the descriptive fields under a single revision check.
    pub fn edit_labeled(
        &mut self,
        original: &Reference,
        work: &Bibliography,
        label: &str,
    ) -> Result<(), EditError<S::Error>> {
        if !work.has_title() {
            return Err(EditError::InvalidTitle);
        }
        match self
            .0
            .replace(original, work, label)
            .map_err(EditError::Storage)?
        {
            EditOutcome::Updated => Ok(()),
            EditOutcome::NotFound => Err(EditError::NotFound),
            EditOutcome::Conflict => Err(EditError::Conflict),
        }
    }
}

impl<S> Library<S> {
    /// Use the supplied store, including read-only adapters.
    pub fn new(store: S) -> Self {
        Self(store)
    }
}

impl<S: ReferenceStore> Library<S> {
    /// Register one work without merging works by author or publication year.
    pub fn register(
        &mut self,
        key: &str,
        work: &Bibliography,
    ) -> Result<ReferenceId, RegistrationError<S::Error>> {
        if !work.has_title() {
            return Err(RegistrationError::InvalidTitle);
        }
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
