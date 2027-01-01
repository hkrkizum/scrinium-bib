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
