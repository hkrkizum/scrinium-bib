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

/// Outcome of checking a tracked destination without granting any new consent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
    /// The saved bibliography already matched the reviewed selection.
    Unchanged,
    /// The replacement was committed.
    Updated,
    /// The replacement was committed. Recheck the tracking record without rewriting the file.
    TrackingPending,
    /// The caller must request explicit review before publication.
    NeedsReview,
}

/// An independent receipt for one affected output, including a failed attempt.
#[derive(Debug, PartialEq, Eq)]
pub struct Update<T, E> {
    /// Destination that was examined.
    pub target: T,
    /// Decision or the adapter's typed error.
    pub result: Result<Change, E>,
}

impl<T, E> Update<T, E> {
    /// Tell clients when to present a review or repair action.
    pub fn needs_attention(&self) -> bool {
        !matches!(self.result, Ok(Change::Unchanged | Change::Updated))
    }
}

/// Run each affected destination once. Never retry a completed destination
/// because an independent destination failed or needs review.
pub fn update_all<T, E>(
    targets: impl IntoIterator<Item = T>,
    mut affected: impl FnMut(&T) -> bool,
    mut refresh: impl FnMut(&T) -> Result<Change, E>,
) -> Vec<Update<T, E>> {
    targets
        .into_iter()
        .filter(|target| affected(target))
        .map(|target| Update {
            result: refresh(&target),
            target,
        })
        .collect()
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
