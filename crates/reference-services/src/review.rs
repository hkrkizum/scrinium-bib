//! Two-phase decisions for edits requiring confirmation.

/// Returning a review never authorizes the change itself.
pub enum Decision<R, T> {
    /// Return the evidence to the caller without writing.
    Review(R),
    /// Only a completed commit returns a new snapshot.
    Applied(T),
}

/// An approval must refer to this exact operation and its source must still match.
/// A stale proposal can never be used to authorize a different change.
pub fn apply<R, T, E>(
    changed: bool,
    approval: Option<R>,
    matches: impl FnOnce(&R) -> bool,
    verify: impl FnOnce(&R) -> Result<(), E>,
    preview: impl FnOnce() -> Result<Option<R>, E>,
    commit: impl FnOnce() -> Result<T, E>,
) -> Result<Decision<R, T>, E> {
    if changed {
        if let Some(review) = approval.filter(matches) {
            verify(&review)?;
        } else if let Some(review) = preview()? {
            return Ok(Decision::Review(review));
        }
    }
    commit().map(Decision::Applied)
}
