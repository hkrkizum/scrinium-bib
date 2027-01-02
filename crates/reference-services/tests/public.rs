//! Exercise the same public entry points as a non-desktop client.
use reference_application::{
    EditError, EditOutcome, Library, ReferenceEditor, ReferenceRegistration,
};
use reference_domain::{Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind};
use reference_services::catalog::{Failure, register, revise};
use std::io;

struct Catalog(bool);

impl ReferenceRegistration for Catalog {
    type Error = io::Error;
    fn insert_reference(
        &mut self,
        _: &CitationKey,
        _: &Bibliography,
    ) -> io::Result<Option<ReferenceId>> {
        if self.0 {
            Ok(Some(ReferenceId(45)))
        } else {
            Err(io::Error::other("offline"))
        }
    }
}

impl ReferenceEditor for Catalog {
    type Error = io::Error;
    fn replace(&mut self, _: &Reference, _: &Bibliography, label: &str) -> io::Result<EditOutcome> {
        assert!(reference_domain::valid_citation_label(label));
        Ok(EditOutcome::Conflict)
    }
}

#[test]
fn non_desktop_client_observes_success_unavailable_and_stale_edits()
-> Result<(), Box<dyn std::error::Error>> {
    let work = Bibliography {
        kind: ReferenceKind::Report,
        title: "Survey".into(),
        authors: vec![],
        year: None,
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: vec![],
    };
    let mut library = Library::new(Catalog(true));
    let id =
        register(&mut library, "survey", &work, "", |_| Failure::Busy).map_err(|_| "not saved")?;
    assert_eq!(id, ReferenceId(45));
    let old = Reference {
        id,
        citation_key: CitationKey::new("survey").ok_or("bad key")?,
        bibliography: work.clone(),
    };
    assert!(matches!(
        revise(&mut library, &old, &work, "label"),
        Err(EditError::Conflict)
    ));
    for invalid in ["a\nb", " ", &"z".repeat(513)] {
        assert!(matches!(
            revise(&mut library, &old, &work, invalid),
            Err(EditError::InvalidCitationLabel)
        ));
    }
    for valid in ["", &"z".repeat(512), "survey"] {
        assert!(matches!(
            revise(&mut library, &old, &work, valid),
            Err(EditError::Conflict)
        ));
    }
    assert_eq!(
        register(
            &mut Library::new(Catalog(false)),
            "survey",
            &work,
            "",
            |_| Failure::Busy
        ),
        Err(Failure::Busy)
    );
    Ok(())
}

#[test]
fn failed_checkpoint_or_cancellation_prevents_mutation() {
    use reference_services::protection::protect;
    let result = protect(true, || Err::<(), _>("disk"), || Ok(123));
    assert_eq!(result, Err("disk"));
    let mut calls = 0;
    let batch = reference_services::attachments::add_many(
        0..20,
        || true,
        |_| {
            calls += 1;
            Ok::<_, ()>(())
        },
        |_| false,
    );
    assert_eq!(calls, 0);
    assert!(batch.cancelled);
}

#[test]
fn attachment_lookup_failure_does_not_launch_any_viewer() {
    let result =
        reference_services::attachments::row_pdf(ReferenceId(1), |_| Err("offline"), || true);
    assert_eq!(result, Err("offline"));
}

#[test]
fn busy_provider_stops_the_remaining_writes() {
    let progress = reference_services::attachments::add_many(
        1..10,
        || false,
        |n| match n {
            2 => Err("invalid"),
            4 => Err("busy"),
            _ => Ok(()),
        },
        |problem| *problem == "busy",
    );
    assert_eq!(progress.saved, 2);
    assert!(progress.busy);
}

#[test]
fn changed_preview_requires_renewed_consent_and_never_writes() {
    use reference_services::review::{Decision, apply};
    let mut writes = 0;
    let changed = apply(
        true,
        Some(1),
        |saved| *saved == 2,
        |_| Ok::<_, ()>(()),
        || Ok(Some(2)),
        || {
            writes += 1;
            Ok(())
        },
    );
    assert!(matches!(changed, Ok(Decision::Review(2))));
    let expired = apply(
        true,
        Some(2),
        |_| true,
        |_| Err("changed"),
        || Ok(None),
        || {
            writes += 1;
            Ok(())
        },
    );
    assert!(matches!(expired, Err("changed")));
    assert_eq!(writes, 0);
}

#[test]
fn research_selection_is_bounded_and_stops_at_first_read_failure() {
    let mut sizes = Vec::new();
    let ids = (1..=521).map(ReferenceId).collect::<Vec<_>>();
    let result = reference_services::research::candidates(&ids, |chunk| {
        sizes.push(chunk.len());
        if sizes.len() == 2 {
            Err(reference_services::contracts::research::Failure::Stale)
        } else {
            Ok(vec![])
        }
    });
    assert!(result.is_err());
    assert_eq!(sizes, [256, 256]);
}

#[test]
fn partial_backup_cannot_be_recorded_as_full_and_archive_failure_keeps_the_report() {
    let mut writes = 0;
    let mut receipts = 0;
    let result = reference_services::protection::backup(
        || {
            writes += 1;
            Ok::<_, ()>(7)
        },
        || Ok((true, ())),
        |()| {
            receipts += 1;
            Ok(())
        },
        Some(|| Err(())),
    );
    assert!(
        matches!(result,Ok(done) if done.partial && done.archive==Some(false) && done.report==7)
    );
    assert_eq!((writes, receipts), (1, 0));
}

#[test]
fn refresh_reports_every_affected_path_without_retrying_a_committed_output() {
    use reference_services::publication::{Change, Update, update_all};
    let mut writes = Vec::new();
    let results = update_all(
        [
            "ignore",
            "unchanged",
            "review",
            "pending",
            "failure",
            "updated",
        ],
        |item| *item != "ignore",
        |item| {
            writes.push(*item);
            match *item {
                "unchanged" => Ok(Change::Unchanged),
                "review" => Ok(Change::NeedsReview),
                "pending" => Ok(Change::TrackingPending),
                "failure" => Err(17),
                _ => Ok(Change::Updated),
            }
        },
    );
    assert_eq!(
        writes,
        ["unchanged", "review", "pending", "failure", "updated"]
    );
    assert_eq!(
        results,
        [
            Update {
                target: "unchanged",
                result: Ok(Change::Unchanged)
            },
            Update {
                target: "review",
                result: Ok(Change::NeedsReview)
            },
            Update {
                target: "pending",
                result: Ok(Change::TrackingPending)
            },
            Update {
                target: "failure",
                result: Err(17)
            },
            Update {
                target: "updated",
                result: Ok(Change::Updated)
            },
        ]
    );
    assert_eq!(results.iter().filter(|x| x.needs_attention()).count(), 3);
}
