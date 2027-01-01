//! Fail-closed preflight for destructive operations.

/// Acquire protection before mutation and hold the lease until the operation
/// finishes, including when the original snapshot is the restore source.
pub fn protect<L, E, T>(
    enabled: bool,
    checkpoint: impl FnOnce() -> Result<L, E>,
    run: impl FnOnce() -> Result<T, E>,
) -> Result<T, E> {
    let _lease = enabled.then(checkpoint).transpose()?;
    run()
}

/// A verified snapshot is committed, regardless of optional follow-up failures.
pub struct Completed<T> {
    /// Result of the single write.
    pub report: T,
    /// At least one source was missing.
    pub partial: bool,
    /// A complete snapshot could not be added to local history.
    pub history_failed: bool,
    /// Optional archive creation result.
    pub archive: Option<bool>,
}

/// Verify before recording the receipt. A partial snapshot must never suppress
/// a reminder. History and archive failures do not repeat the original write.
pub fn backup<T, S, E>(
    write: impl FnOnce() -> Result<T, E>,
    verify: impl FnOnce() -> Result<(bool, S), E>,
    receipt: impl FnOnce(S) -> Result<(), E>,
    archive: Option<impl FnOnce() -> Result<(), E>>,
) -> Result<Completed<T>, E> {
    let report = write()?;
    let (partial, stats) = verify()?;
    Ok(Completed {
        report,
        partial,
        history_failed: !partial && receipt(stats).is_err(),
        archive: archive.map(|run| run().is_ok()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_checkpoint_cannot_be_pruned_during_restore() {
        let lock = std::cell::RefCell::new(());
        let result = protect(
            true,
            || lock.try_borrow_mut(),
            || Ok(lock.try_borrow_mut().is_err()),
        );
        assert!(matches!(result, Ok(true)));
        assert!(lock.try_borrow_mut().is_ok());
    }
}
