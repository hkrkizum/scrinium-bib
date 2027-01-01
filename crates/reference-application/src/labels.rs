use reference_domain::{Label, LabelId, LabelKind, ReferenceId};
use thiserror::Error;

use crate::library::Library;

/// Reason why a change to a tag or collection failed.
#[derive(Debug, Error)]
pub enum LabelError<E> {
    /// A name must contain visible text and no control characters.
    #[error("invalid label name")]
    InvalidName,
    /// Another label of this kind already has this name.
    #[error("label name already in use")]
    DuplicateName,
    /// A label or one of the selected works does not exist.
    #[error("label or reference not found")]
    NotFound,
    /// Another writer changed the label since it was displayed.
    #[error("label has changed")]
    Conflict,
    /// The store could not commit the change.
    #[error("could not save label changes")]
    Storage(#[source] E),
}

/// Storage operations for tags, collections and their many-to-many links.
pub trait LabelStore {
    /// Failure reported by the persistence implementation.
    type Error: std::error::Error + 'static;

    /// Read labels in kind and name order.
    fn labels(&self) -> Result<Vec<Label>, Self::Error>;

    /// Insert a label with a validated name, enforcing uniqueness within its kind.
    fn create_label(
        &mut self,
        kind: LabelKind,
        name: &str,
    ) -> Result<Label, LabelError<Self::Error>>;

    /// Rename only if the original label still matches.
    fn rename_label(
        &mut self,
        original: &Label,
        name: &str,
    ) -> Result<Label, LabelError<Self::Error>>;

    /// Change all selected links atomically. Repeating the same change is safe.
    fn set_membership(
        &mut self,
        label: LabelId,
        ids: &[ReferenceId],
        assigned: bool,
    ) -> Result<(), LabelError<Self::Error>>;
}

fn checked_name<E>(name: &str) -> Result<&str, LabelError<E>> {
    let trimmed = name.trim();
    if trimmed.is_empty() || name.chars().any(char::is_control) {
        return Err(LabelError::InvalidName);
    }
    Ok(trimmed)
}

impl<S: LabelStore> Library<S> {
    /// List all collections and tags, including those with no members.
    pub fn labels(&self) -> Result<Vec<Label>, S::Error> {
        self.0.labels()
    }

    /// Create a tag or collection. Surrounding spaces are ignored.
    pub fn create_label(
        &mut self,
        kind: LabelKind,
        name: &str,
    ) -> Result<Label, LabelError<S::Error>> {
        self.0.create_label(kind, checked_name(name)?)
    }

    /// Rename a label without changing its identity or memberships.
    pub fn rename_label(
        &mut self,
        original: &Label,
        name: &str,
    ) -> Result<Label, LabelError<S::Error>> {
        self.0.rename_label(original, checked_name(name)?)
    }

    /// Assign or remove a label for every selected work without copying or deleting works.
    pub fn set_membership(
        &mut self,
        label: LabelId,
        ids: &[ReferenceId],
        assigned: bool,
    ) -> Result<(), LabelError<S::Error>> {
        self.0.set_membership(label, ids, assigned)
    }
}
