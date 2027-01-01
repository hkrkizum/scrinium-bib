use scrinium_e2e::runner::{jobs, verify};

#[test]
fn serial_and_parallel_require_exactly_two_suites() {
    for bad in ["", "0", "3", "all"] {
        assert!(jobs(bad).is_err())
    }
    assert!(matches!(jobs("1"), Ok(1)));
    assert!(matches!(jobs("2"), Ok(2)));
}
#[test]
fn no_silent_skip_duplicate_or_cross_suite_pass() {
    let expected = ["library.one", "library.two"];
    assert!(verify(&[], &[], true).is_err());
    assert!(verify(&expected, &expected, true).is_ok());
    assert!(verify(&expected, &expected, false).is_err());
    assert!(verify(&expected, &["library.one"], true).is_err());
    assert!(verify(&expected, &["library.two", "library.one"], true).is_err());
    assert!(verify(&expected, &["library.one", "library.one"], true).is_err());
    assert!(verify(&expected, &["library.one", "manuscripts.two"], true).is_err());
}
