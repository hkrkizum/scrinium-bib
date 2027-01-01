//! Validate a reviewed set and distinguish a committed write from subsequent work.
use reference_domain::{Reference, ReferenceId, selection::distinct};

/// Require a nonempty selection whose stored records still match the snapshot.
pub fn unchanged<E>(
    works: &[Reference],
    read: impl FnOnce(&[ReferenceId]) -> Result<Vec<Reference>, E>,
) -> bool {
    let Some(works) = distinct(works) else {
        return false;
    };
    let ids = works.iter().map(|r| r.id).collect::<Vec<_>>();
    !ids.is_empty() && read(&ids).is_ok_and(|rows| rows.as_slice() == works.as_ref())
}

/// All variants represent a successful exclusive publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Published {
    /// No update link requested.
    Saved,
    /// Automatic updates were enabled.
    Tracked,
    /// Only the follow-up registration failed.
    TrackingFailed,
}

/// Revalidate, commit once and optionally register tracking. Never retry a
/// successful publication because a later tracking step failed.
pub fn publish<S, T, E>(
    source: Option<S>,
    check: impl FnOnce() -> Result<(), E>,
    save: impl FnOnce() -> Result<(), E>,
    track: impl FnOnce(S) -> Result<T, E>,
) -> Result<Published, E> {
    check()?;
    save()?;
    Ok(match source {
        None => Published::Saved,
        Some(source) => {
            if track(source).is_ok() {
                Published::Tracked
            } else {
                Published::TrackingFailed
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejected_snapshot_prevents_both_file_and_tracking_writes() {
        let mut writes = 0;
        let mut links = 0;
        let status = publish(
            Some(1),
            || Err("changed"),
            || {
                writes += 1;
                Ok(())
            },
            |_| {
                links += 1;
                Ok(())
            },
        );
        assert_eq!(status, Err("changed"));
        assert_eq!((writes, links), (0, 0));
    }
    #[test]
    fn tracking_failure_is_not_a_failed_save() {
        let status = publish(Some(1), || Ok(()), || Ok(()), |_| Err::<(), _>("lock"));
        assert_eq!(status, Ok(Published::TrackingFailed));
    }
}
