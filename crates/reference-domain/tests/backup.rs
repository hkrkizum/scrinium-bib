//! The backup policy can be exercised without a file, database or clock.
use reference_domain::retention::{Limits, unprotected};

#[test]
fn protection_is_per_association_and_missing_hashes_do_not_match() {
    let current = ["present".into(), "present".into(), "".into(), "new".into()];
    let full = ["present".into(), "".into()];
    assert_eq!(unprotected(5, &current, &[1, 1, 2, 4], &full), (3, 6));
}

#[test]
fn time_thresholds_are_inclusive_and_never_wrap_to_negative_seconds() {
    let limits = Limits {
        count: 10,
        megabytes: 1,
        days: 1,
    };
    assert!(!limits.due(Some(0), 86399, 9, 0));
    assert!(limits.due(Some(0), 86400, 9, 0));
    assert!(limits.due(None, 1, 0, 0));
    assert!(limits.due(Some(0), 1, 10, 0));
    assert!(limits.due(Some(0), 1, 0, 1048576));
    assert!(
        !Limits {
            days: u64::MAX,
            ..limits
        }
        .due(Some(0), 1, 0, 0)
    );
}
