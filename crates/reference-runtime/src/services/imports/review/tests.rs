use super::*;
use crate::services::imports::{Format, Reply};
use std::sync::atomic::AtomicBool;

#[test]
fn skipping_or_resetting_a_pdf_retry_revokes_consent_even_if_keep_is_reselected()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let file = dir.path().join("source.xml");
    std::fs::write(
        &file,
        "<record><ref-type>17</ref-type><title>Study</title><pmid>123</pmid><pdf-urls><url>a.pdf</url></pdf-urls></record>",
    )?;
    let mut library =
        reference_application::Library::new(reference_storage::SqliteStore::open(&db)?);
    let run =
        |request: Request| request.run(&db, &AtomicBool::new(false), async_channel::bounded(1).0);
    let preview = |resume| Request::Preview {
        file: file.clone(),
        format: Format::EndNoteXml,
        source: "Example".to_owned(),
        root: Some(dir.path().to_owned()),
        resume,
    };
    let Reply::Preview(plan) = run(preview(None))? else {
        return Err("missing preview".into());
    };
    let fresh = Review::new(plan);
    assert_eq!(fresh.action(0), Some(Action::Insert));
    let Reply::Completed(first) = run(fresh.request(false).ok_or("insert")?)? else {
        return Err("missing summary".into());
    };
    let old = library.list()?.remove(0);
    let mut local = old.bibliography.clone();
    local.pmid = Some("456".into());
    library.edit(&old, &local)?;
    std::fs::write(dir.path().join("a.pdf"), b"%PDF-1.5 A")?;
    let Reply::Preview(plan) = run(preview(Some(first.batch)))? else {
        return Err("missing retry".into());
    };
    let mut review = Review::new(plan);
    assert_eq!(review.counts().conflicts, 1);
    assert!(review.edit(0, Edit::Action(Action::Update)).is_err());
    assert!(review.edit(0, Edit::Fill).is_err());
    for reset in [false, true] {
        review.edit(0, Edit::Attachment(0, true))?;
        assert!(review.preview().attachment_approved(0, 0));
        if reset {
            review.defaults();
        } else {
            review.edit(0, Edit::Action(Action::Skip))?;
            assert!(review.edit(0, Edit::Attachment(0, true)).is_err());
            review.edit(0, Edit::Action(Action::Keep))?;
        }
        assert!(!review.preview().attachment_approved(0, 0));
    }
    let Reply::Completed(summary) = run(review.request(false).ok_or("apply")?)? else {
        return Err("missing summary".into());
    };
    assert_eq!((summary.attached, summary.held), (0, 1));
    Ok(())
}

#[test]
fn field_review_preserves_notes_and_resets_to_skip_when_cleared()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    drop(reference_storage::SqliteStore::open(&db)?);
    let file = dir.path().join("data.ris");
    let run =
        |request: Request| request.run(&db, &AtomicBool::new(false), async_channel::bounded(1).0);
    let preview = || Request::Preview {
        file: file.clone(),
        format: Format::Ris,
        source: "Example".to_owned(),
        root: None,
        resume: None,
    };
    std::fs::write(
        &file,
        "TY  - JOUR\nID  - A\nTI  - Local\nN1  - Private\nER  -\n",
    )?;
    let Reply::Preview(plan) = run(preview())? else {
        return Err("missing preview".into());
    };
    let mut first = Review::new(plan);
    assert_eq!(first.counts().new, 1);
    assert_eq!(first.action(0), Some(Action::Insert));
    assert!(first.edit(0, Edit::Action(Action::Update)).is_err());
    assert!(first.edit(1, Edit::Action(Action::Skip)).is_err());
    assert!(first.edit(0, Edit::Attachment(0, true)).is_err());
    assert!(first.edit(0, Edit::Toggle(Field::Title, true)).is_err());
    assert_eq!(first.action(0), Some(Action::Insert));
    first.skip_all();
    assert_eq!(first.impact().selected, 0);
    assert!(first.request(true).is_none());
    first.defaults();
    run(first.request(false).ok_or("insert")?)?;
    std::fs::write(
        &file,
        "TY  - JOUR\nID  - A\nTI  - New\nAB  - Added\nER  -\n",
    )?;
    let Reply::Preview(changed) = run(preview())? else {
        return Err("missing change".into());
    };
    let mut review = Review::new(changed);
    assert_eq!(review.counts().review, 1);
    review.edit(0, Edit::Fill)?;
    assert_eq!(review.action(0), Some(Action::Reconcile));
    assert_eq!(
        review.selection(0),
        Some(&Selection::from([Field::Abstract]))
    );
    assert!(review.request(false).is_none());
    review.edit(0, Edit::Toggle(Field::Title, true))?;
    assert_eq!(review.selection(0).ok_or("selection")?.len(), 2);
    review.edit(0, Edit::Clear)?;
    assert_eq!(review.action(0), Some(Action::Skip));
    assert!(!review.has_selection());
    review.edit(0, Edit::Fill)?;
    review.edit(0, Edit::Action(Action::Keep))?;
    assert!(!review.has_selection());
    assert_eq!(review.impact().updates, 0);
    review.edit(0, Edit::Fill)?;
    let request = review.request(true).ok_or("reconcile")?;
    // Subsequent changes to the review cannot change the approved write.
    review.skip_all();
    assert!(!review.has_selection());
    let Reply::Completed(summary) = run(request)? else {
        return Err("missing summary".into());
    };
    assert_eq!(summary.updated, 1);
    let Reply::Preview(replay) = run(preview())? else {
        return Err("missing replay".into());
    };
    let existing = &replay
        .row(0)
        .ok_or("row")?
        .existing
        .ok_or("missing work")?
        .bibliography;
    assert_eq!(existing.title, "Local");
    assert_eq!(existing.abstract_text.as_deref(), Some("Added"));
    assert!(
        existing
            .metadata
            .iter()
            .any(|m| m.name == "notes" && m.value == "Private")
    );
    Ok(())
}

#[test]
fn counts_each_record_once_even_when_a_conflict_also_has_missing_files() {
    let mut counts = Counts::default();
    for (status, missing, conflict) in [
        (Status::New, 3, false),
        (Status::Existing, 0, false),
        (Status::Invalid, 1, false),
        (Status::Changed, 1, true),
        (Status::Ambiguous, 0, false),
        (Status::KeyConflict, 0, false),
        (Status::Trashed, 0, false),
        (Status::Merged, 0, false),
    ] {
        counts.add(status, missing, conflict);
    }
    assert_eq!(
        counts,
        Counts {
            new: 1,
            existing: 1,
            review: 5,
            invalid: 1,
            missing: 5,
            conflicts: 1
        }
    );
}

#[test]
fn durable_result_classifies_cancellation_and_warnings_independently_of_button_timing() {
    let complete = Summary {
        skipped: 1,
        ..Default::default()
    };
    let missing = Summary {
        missing: 2,
        ..Default::default()
    };
    let stopped = Summary {
        stopped: true,
        ..missing.clone()
    };
    let unfinished = Summary {
        pending: 1,
        ..Default::default()
    };
    assert_eq!(Completion::from(&complete), Completion::Done);
    assert_eq!(Completion::from(&missing), Completion::Issues);
    assert_eq!(Completion::from(&unfinished), Completion::Issues);
    assert_eq!(Completion::from(&stopped), Completion::Stopped);
}

#[test]
fn configured_notifications_only_filter_successes() {
    let slow = Duration::from_secs(6);
    assert!(!Completion::Done.notify(slow, false, 0));
    assert!(!Completion::Done.notify(slow, true, 7));
    assert!(Completion::Done.notify(slow, true, 6));
    assert!(Completion::Done.notify(Duration::ZERO, true, 0));
    for state in [Completion::Issues, Completion::Stopped] {
        assert!(state.notify(Duration::ZERO, false, 10));
    }
}
