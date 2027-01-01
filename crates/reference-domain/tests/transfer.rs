use reference_domain::{
    ReferenceId,
    transfer::{Action, Decision, History, Source, Status, conflicting_targets},
};

#[test]
fn a_reused_origin_only_matches_a_single_current_version() {
    let a = ReferenceId(1);
    let b = ReferenceId(2);
    let history = |events: &[(Option<ReferenceId>, bool)]| {
        let mut log = History::default();
        for &(id, matches) in events {
            log.observe(id, matches);
        }
        log.resolve()
    };
    assert_eq!(history(&[]), Source::Unseen);
    assert_eq!(history(&[(None, false)]), Source::Deleted);
    assert_eq!(history(&[(Some(a), false)]), Source::Linked(a, false));
    assert_eq!(
        history(&[(Some(a), true), (Some(b), false)]),
        Source::Linked(a, true)
    );
    assert_eq!(
        history(&[(Some(a), false), (Some(a), true), (None, false)]),
        Source::Unresolved
    );
    assert_eq!(
        history(&[(Some(a), true), (None, true)]),
        Source::Unresolved
    );
}

#[test]
fn action_matrix_distinguishes_review_retries_and_verified_merges() {
    for status in [
        Status::New,
        Status::Existing,
        Status::Changed,
        Status::Ambiguous,
        Status::Merged,
        Status::Trashed,
        Status::Invalid,
        Status::KeyConflict,
    ] {
        for action in [
            Action::Skip,
            Action::Insert,
            Action::Keep,
            Action::Update,
            Action::Separate,
            Action::Reconcile,
        ] {
            assert_eq!(
                status.decision(action, false, false).is_some(),
                status.choices().contains(&action)
            );
        }
    }
    assert_eq!(
        Status::Changed.decision(Action::Skip, false, false),
        Some(Decision::Review)
    );
    assert_eq!(
        Status::Invalid.decision(Action::Skip, false, false),
        Some(Decision::Fail)
    );
    assert_eq!(
        Status::Merged.decision(Action::Reconcile, true, false),
        Some(Decision::MergeUpdate)
    );
    assert_eq!(
        Status::Existing.decision(Action::Reconcile, true, true),
        None
    );
    assert_eq!(Status::New.decision(Action::Reconcile, true, false), None);
    assert_eq!(
        Status::Ambiguous.decision(Action::Reconcile, true, false),
        Some(Decision::Update)
    );
}

#[test]
fn keep_can_repeat_but_a_writer_needs_its_own_target() {
    let same = Some(ReferenceId(1));
    assert_eq!(
        conflicting_targets([(same, Action::Keep), (same, Action::Keep)]),
        None
    );
    for (first, last) in [
        (Action::Keep, Action::Reconcile),
        (Action::Update, Action::Keep),
        (Action::Reconcile, Action::Update),
    ] {
        assert_eq!(
            conflicting_targets([(same, first), (same, Action::Separate), (same, last)]),
            Some(2)
        );
    }
}
