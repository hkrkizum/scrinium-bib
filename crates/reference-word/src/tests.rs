use super::*;

fn empty() -> Snapshot {
    Snapshot {
        document_id: "instance-1".into(),
        revision: 1,
        start: 10,
        end: 10,
        main_body: true,
        read_only: false,
        protected: false,
        tracked_changes: false,
        cwyw: false,
        other_bibliography: false,
        unsupported_fields: false,
        sources: vec![],
        citations: vec![],
        bibliographies: 0,
    }
}

fn record(id: i64) -> Record {
    Record {
        library_id: "library-1".into(),
        reference_id: ReferenceId(id),
        fingerprint: "version-1".into(),
    }
}

fn source(tag: &str, managed: Option<Record>) -> Source {
    Source {
        tag: tag.into(),
        managed,
        fingerprint: "version-1".into(),
    }
}

fn plan(doc: &Snapshot, operation: Operation) -> Result<Plan, Blocked> {
    Session::default().begin(1, doc, Ok(doc), operation)
}

fn aba() -> Snapshot {
    Snapshot {
        start: 40,
        end: 40,
        sources: vec![
            source("SCR1", Some(record(1))),
            source("SCR2", Some(record(2))),
            source("manual", None),
        ],
        citations: vec![
            (10, "SCR1".into()),
            (20, "SCR2".into()),
            (30, "SCR1".into()),
        ],
        bibliographies: 1,
        ..empty()
    }
}

#[test]
fn at05_insert_a_b_a_and_reinspect_after_reopen() -> Result<(), Blocked> {
    let mut doc = empty();
    for (id, position, tag, new) in [
        (1, 10, "SCR1", true),
        (2, 20, "SCR2", true),
        (1, 30, "SCR1", false),
    ] {
        doc.start = position;
        doc.end = position;
        let result = plan(&doc, Operation::Insert(record(id)))?;
        let mut expected = vec![];
        if new {
            expected.push(Step::AddSource {
                tag: tag.into(),
                record: record(id),
            });
            doc.sources.push(source(tag, Some(record(id))));
        }
        expected.push(Step::InsertCitation {
            at: position,
            tag: tag.into(),
        });
        assert_eq!(result.steps, expected);
        doc.citations.push((position, tag.into()));
    }
    doc.start = 80;
    doc.end = 80;
    assert_eq!(
        plan(&doc, Operation::CreateBibliography)?.steps,
        [Step::AddBibliography { at: 80 }]
    );
    doc.bibliographies = 1;
    doc.document_id = "reopened".into();
    for op in [
        Operation::Refresh,
        Operation::Refresh,
        Operation::CreateBibliography,
    ] {
        let result = plan(&doc, op)?;
        assert_eq!(result.steps, [Step::UpdateBibliography]);
        assert_eq!(result.cited_tags, ["SCR1", "SCR2"]);
    }
    assert_eq!(doc.sources.len(), 2);
    assert_eq!(doc.citations.len(), 3);
    Ok(())
}

#[test]
fn at05_insert_in_middle_and_rescan_after_manual_edits() -> Result<(), Blocked> {
    let mut doc = aba();
    doc.start = 15;
    doc.end = 15;
    let result = plan(&doc, Operation::Insert(record(3)))?;
    assert_eq!(result.cited_tags, ["SCR1", "SCR3", "SCR2"]);
    assert_eq!(result.steps.last(), Some(&Step::UpdateBibliography));
    doc.citations = vec![
        (10, "SCR2".into()),
        (20, "SCR1".into()),
        (30, "SCR1".into()),
    ];
    assert_eq!(plan(&doc, Operation::Refresh)?.cited_tags, ["SCR2", "SCR1"]);
    doc.citations.remove(0);
    let result = plan(&doc, Operation::Refresh)?;
    assert_eq!(result.cited_tags, ["SCR1"]);
    assert_eq!(result.steps, [Step::UpdateBibliography]);
    assert_eq!(doc.sources.len(), 3);
    Ok(())
}

#[test]
fn tags_do_not_claim_another_library_or_manual_source() -> Result<(), Blocked> {
    let mut doc = empty();
    let mut other = record(1);
    other.library_id = "library-2".into();
    doc.sources = vec![source("scr1", None), source("SCR1_2", Some(other))];
    let result = plan(&doc, Operation::Insert(record(1)))?;
    assert_eq!(
        result.steps.first(),
        Some(&Step::AddSource {
            tag: "SCR1_3".into(),
            record: record(1)
        })
    );
    doc.sources.push(source("previous", Some(record(1))));
    assert_eq!(
        plan(&doc, Operation::Insert(record(1)))?.steps,
        [Step::InsertCitation {
            at: 10,
            tag: "previous".into()
        }]
    );
    Ok(())
}

#[test]
fn at05_correction_requires_explicit_approval_of_the_observed_source() -> Result<(), Blocked> {
    let mut doc = aba();
    let mut changed = record(1);
    changed.fingerprint = "version-2".into();
    assert_eq!(
        plan(&doc, Operation::Insert(changed.clone())),
        Err(Blocked::ApprovalRequired)
    );
    let approved = Operation::ApplyCorrection(changed.clone());
    assert_eq!(
        plan(&doc, approved.clone())?.steps,
        [
            Step::ReplaceSource {
                tag: "SCR1".into(),
                record: changed
            },
            Step::UpdateCitations { tag: "SCR1".into() },
            Step::UpdateBibliography,
        ]
    );
    doc.sources[0].fingerprint = "manual-edit".into();
    assert_eq!(plan(&doc, approved), Err(Blocked::SourceChanged));
    assert_eq!(
        plan(&empty(), Operation::ApplyCorrection(record(1))),
        Err(Blocked::MissingSource)
    );
    Ok(())
}

#[test]
fn inconsistent_documents_do_not_generate_writes() {
    let refresh = |doc: &Snapshot| plan(doc, Operation::Refresh);
    assert_eq!(refresh(&empty()), Err(Blocked::MissingBibliography));
    let mut doc = aba();
    doc.bibliographies = 2;
    assert_eq!(refresh(&doc), Err(Blocked::MultipleBibliographies));
    doc = aba();
    doc.sources.push(source("scr1", None));
    assert_eq!(refresh(&doc), Err(Blocked::AmbiguousSource));
    doc = aba();
    doc.sources.push(source("copy", Some(record(1))));
    assert_eq!(refresh(&doc), Err(Blocked::AmbiguousSource));
    doc = aba();
    doc.sources.remove(0);
    assert_eq!(refresh(&doc), Err(Blocked::MissingSource));
}

#[test]
fn at06_recheck_the_live_word_instance_immediately_before_writing() {
    let doc = aba();
    let attempt = |live: Result<&Snapshot, Blocked>| {
        Session::default().begin(1, &doc, live, Operation::Insert(record(1)))
    };
    for reason in [
        Blocked::WordNotRunning,
        Blocked::NoDocument,
        Blocked::Busy,
        Blocked::Disconnected,
    ] {
        assert_eq!(attempt(Err(reason)), Err(reason));
    }
    for (live, reason) in [
        (
            Snapshot {
                document_id: "other".into(),
                ..aba()
            },
            Blocked::DocumentChanged,
        ),
        (
            Snapshot {
                revision: 2,
                ..aba()
            },
            Blocked::DocumentChanged,
        ),
        (
            Snapshot {
                citations: vec![],
                ..aba()
            },
            Blocked::DocumentChanged,
        ),
        (
            Snapshot {
                start: 30,
                end: 30,
                ..aba()
            },
            Blocked::CursorMoved,
        ),
        (Snapshot { end: 42, ..aba() }, Blocked::Selection),
        (
            Snapshot {
                main_body: false,
                ..aba()
            },
            Blocked::OutsideBody,
        ),
        (
            Snapshot {
                read_only: true,
                ..aba()
            },
            Blocked::ReadOnly,
        ),
        (
            Snapshot {
                protected: true,
                ..aba()
            },
            Blocked::Protected,
        ),
        (
            Snapshot {
                tracked_changes: true,
                ..aba()
            },
            Blocked::TrackedChanges,
        ),
        (
            Snapshot {
                cwyw: true,
                ..aba()
            },
            Blocked::Cwyw,
        ),
        (
            Snapshot {
                other_bibliography: true,
                ..aba()
            },
            Blocked::OtherBibliography,
        ),
        (
            Snapshot {
                unsupported_fields: true,
                ..aba()
            },
            Blocked::UnsupportedFields,
        ),
    ] {
        assert_eq!(attempt(Ok(&live)), Err(reason));
        if !matches!(reason, Blocked::DocumentChanged | Blocked::CursorMoved) {
            assert_eq!(plan(&live, Operation::Refresh), Err(reason));
        }
    }
}

#[test]
fn at06_unknown_outcome_requires_reconciliation_and_never_replays() -> Result<(), Blocked> {
    let doc = aba();
    let mut session = Session::default();
    session.begin(7, &doc, Ok(&doc), Operation::Insert(record(1)))?;
    assert_eq!(
        session.begin(8, &doc, Ok(&doc), Operation::Refresh),
        Err(Blocked::Reconcile(7))
    );
    assert_eq!(session.confirm(6), Err(Blocked::Reconcile(7)));
    session.confirm(7)?;
    for id in [6, 7] {
        assert_eq!(
            session.begin(id, &doc, Ok(&doc), Operation::Refresh),
            Err(Blocked::Replay)
        );
    }
    session.begin(8, &doc, Ok(&doc), Operation::Refresh)?;
    Ok(())
}

#[test]
fn malformed_bindings_and_incomplete_reads_fail_closed() {
    for bad in [
        record(0),
        Record {
            library_id: String::new(),
            ..record(1)
        },
        Record {
            fingerprint: String::new(),
            ..record(1)
        },
    ] {
        assert_eq!(
            plan(&empty(), Operation::Insert(bad)),
            Err(Blocked::AmbiguousSource)
        );
    }
    let mut doc = aba();
    doc.citations.reverse();
    assert_eq!(
        plan(&doc, Operation::Refresh),
        Err(Blocked::UnsupportedFields)
    );
    for (tag, managed) in [("bad tag", Some(record(1))), (" scr1 ", None)] {
        let doc = Snapshot {
            sources: vec![source(tag, managed)],
            ..empty()
        };
        assert_eq!(
            plan(&doc, Operation::Insert(record(1))),
            Err(Blocked::AmbiguousSource)
        );
    }
}

#[test]
fn manual_citations_stay_in_the_bibliography_without_becoming_managed() -> Result<(), Blocked> {
    let mut doc = aba();
    doc.citations.insert(0, (5, "manual".into()));
    let result = plan(&doc, Operation::Refresh)?;
    assert_eq!(result.cited_tags, ["manual", "SCR1", "SCR2"]);
    assert_eq!(result.steps, [Step::UpdateBibliography]);
    Ok(())
}

#[test]
fn cluster_plans_all_records_before_arming_a_single_edit() -> Result<(), Blocked> {
    let mut doc = aba();
    doc.citations[1].0 = 10;
    let mut session = Session::default();
    for invalid in [
        vec![],
        vec![record(2), record(2)],
        vec![
            record(3),
            Record {
                fingerprint: "different".into(),
                ..record(1)
            },
        ],
    ] {
        assert!(
            session
                .begin_cluster(1, &doc, Ok(&doc), invalid, false)
                .is_err()
        );
    }
    let result = session.begin_cluster(1, &doc, Ok(&doc), vec![record(3), record(2)], true)?;
    assert_eq!(result.cited_tags, ["SCR3", "SCR2"]);
    assert_eq!(
        result.steps,
        [
            Step::AddSource {
                tag: "SCR3".into(),
                record: record(3)
            },
            Step::UpdateBibliography
        ]
    );
    assert_eq!(
        session.begin_cluster(2, &doc, Ok(&doc), vec![record(2)], true),
        Err(Blocked::Reconcile(1))
    );
    session.confirm(1)?;
    Ok(())
}

#[test]
fn native_sites_keep_group_order_original_tags_and_distinct_repeated_fields() -> Result<(), Blocked>
{
    let mut doc = aba();
    doc.citations = vec![
        (0, "SCR2".into()),
        (0, "SCR1".into()),
        (u32::MAX, "scr2".into()),
    ];
    let sites = doc.citation_sites()?;
    assert_eq!(sites.groups, [vec!["SCR2", "SCR1"], vec!["scr2"]]);
    assert_eq!(sites.first_use, ["SCR2", "SCR1"]);
    assert_eq!(plan(&doc, Operation::Refresh)?.cited_tags, sites.first_use);
    doc.start = 0;
    doc.end = 0;
    assert_eq!(
        plan(&doc, Operation::Insert(record(1)))?.cited_tags,
        ["SCR1", "SCR2"]
    );
    doc.citations[2].0 = 0;
    assert_eq!(doc.citation_sites(), Err(Blocked::UnsupportedFields));
    Ok(())
}
