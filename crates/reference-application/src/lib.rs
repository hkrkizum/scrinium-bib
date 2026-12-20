//! Registration, listing and search use cases.

mod search;

pub use crate::search::{
    ReferenceSearch, SearchFilter, SearchPage, SearchRequest, SearchResults, SearchSort,
};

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

    /// Read all references in registration order.
    fn list(&self) -> Result<Vec<Reference>, Self::Error>;
}

/// Reason why registration did not complete.
#[derive(Debug, Error)]
pub enum RegistrationError<E> {
    /// The supplied key is empty or contains whitespace or controls.
    #[error("invalid citation key")]
    InvalidCitationKey,
    /// The key already identifies another reference.
    #[error("citation key already in use")]
    DuplicateCitationKey,
    /// The store could not commit the work.
    #[error("could not save reference")]
    Storage(#[source] E),
}

/// Application entry point for a local library.
pub struct Library<S>(S);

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

    /// List saved works in registration order.
    pub fn list(&self) -> Result<Vec<Reference>, S::Error> {
        self.0.list()
    }
}
