use super::*;
use reference_domain::{MetadataField, ReferenceKind};

#[test]
fn clean_drafts_need_no_prompt_but_invalid_inputs_and_type_changes_do() {
    let kind = ReferenceKind::Book;
    let fresh = || Draft {
        kind: Some(kind),
        ..Draft::default()
    };
    assert!(!registration_changed(Ok(fresh()), kind));
    assert!(registration_changed(
        Err(crate::ui::FormError::Author),
        kind
    ));
    assert!(registration_changed(
        Ok(Draft {
            year: "bad".into(),
            ..fresh()
        }),
        kind
    ));
    assert!(registration_changed(
        Ok(Draft {
            kind: Some(ReferenceKind::Chapter),
            ..fresh()
        }),
        kind
    ));
    assert!(registration_changed(
        Ok(Draft {
            metadata: vec![MetadataField {
                name: "notes".into(),
                value: "not submitted".into(),
                author: None,
            }],
            ..fresh()
        }),
        kind
    ));
    assert!(!label_changed(None, ""));
    assert!(!label_changed(Some("tag"), "tag"));
    assert!(label_changed(Some("tag"), ""));
    assert!(label_changed(None, "new"));
}

#[test]
fn close_and_switch_must_resolve_every_draft_including_parked_registration() {
    for intent in [Leave::Close, Leave::Switch] {
        let mut drafts = Drafts {
            edit: Some(true),
            registration: true,
            label: true,
            ..Drafts::default()
        };
        assert_eq!(drafts.decide(intent), Decision::Ask(Subject::Edit));
        drafts.edit = Some(false);
        assert_eq!(drafts.decide(intent), Decision::Ask(Subject::Registration));
        drafts.edit = None;
        assert_eq!(drafts.decide(intent), Decision::Ask(Subject::Registration));
        drafts.registration = false;
        assert_eq!(drafts.decide(intent), Decision::Ask(Subject::Label));
        drafts.label = false;
        assert_eq!(drafts.decide(intent), Decision::Finish);
    }
}

#[test]
fn targeted_cancel_must_not_clear_the_other_forms() {
    let mut drafts = Drafts {
        edit: Some(true),
        registration: true,
        label: true,
        ..Drafts::default()
    };
    assert_eq!(drafts.decide(Leave::Editor), Decision::Ask(Subject::Edit));
    assert_eq!(drafts.decide(Leave::Label), Decision::Ask(Subject::Label));
    drafts.edit = Some(false);
    assert_eq!(drafts.decide(Leave::Editor), Decision::Finish);
    drafts.edit = None;
    assert_eq!(
        drafts.decide(Leave::Editor),
        Decision::Ask(Subject::Registration)
    );
    drafts.label = false;
    assert_eq!(drafts.decide(Leave::Label), Decision::Finish);
}

#[test]
fn composing_and_in_flight_writes_can_never_be_discarded() {
    for intent in [Leave::Close, Leave::Switch, Leave::Editor, Leave::Label] {
        for drafts in [
            Drafts {
                composing: true,
                ..Drafts::default()
            },
            Drafts {
                busy: true,
                registration: true,
                ..Drafts::default()
            },
        ] {
            assert_eq!(drafts.decide(intent), Decision::Wait);
        }
    }
}

#[test]
fn only_the_successful_requested_write_may_resume_a_pending_exit() {
    let mut pending = Some((Subject::Registration, Leave::Close));
    assert_eq!(complete(&mut pending, Subject::Label, true), None);
    assert_eq!(complete(&mut pending, Subject::Registration, false), None);
    assert_eq!(complete(&mut pending, Subject::Registration, true), None);
    pending = Some((Subject::Label, Leave::Switch));
    assert_eq!(
        complete(&mut pending, Subject::Label, true),
        Some(Leave::Switch)
    );
    assert_eq!(complete(&mut pending, Subject::Label, true), None);
}
