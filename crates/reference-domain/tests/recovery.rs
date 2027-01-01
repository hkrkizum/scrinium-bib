use reference_domain::{
    ReferenceId,
    backup::{Coverage, CoverageKind, MissingPdf, RestoreOptions, Review},
    pdf_text::{Flow, Segment},
    transfer::{Retry, RetryLine, Status},
};

#[test]
fn retry_preserves_positions_and_newest_proof_per_slot() -> Result<(), &'static str> {
    let line = RetryLine {
        position: 1,
        missing: true,
        same_input: true,
        status: Status::Existing,
        expected: Some(ReferenceId(9)),
        saved: Some(ReferenceId(9)),
    };
    let mut retry = Retry::new(4, true);
    assert!(retry.observe(line).ok_or("current")?);
    retry.inherit(1, 0, "newer");
    assert!(retry.observe(line).ok_or("older")?);
    retry.inherit(1, 0, "older");
    retry.inherit(1, 1, "other");
    assert!(
        !retry
            .observe(RetryLine {
                position: 0,
                missing: false,
                ..line
            })
            .ok_or("done")?
    );
    assert!(
        !retry
            .observe(RetryLine {
                position: 0,
                same_input: false,
                ..line
            })
            .ok_or("superseded")?
    );
    assert_eq!(
        retry.pending().collect::<Vec<_>>(),
        [(1, true), (2, false), (3, false)]
    );
    assert_eq!(
        retry.observe(RetryLine {
            missing: false,
            ..line
        }),
        None
    );
    let copies = retry.into_receipts();
    assert_eq!(copies.get(&(1, 0)), Some(&"newer"));
    assert_eq!(copies.get(&(1, 1)), Some(&"other"));
    for wrong in [
        RetryLine {
            position: 9,
            ..line
        },
        RetryLine {
            same_input: false,
            ..line
        },
        RetryLine {
            status: Status::Merged,
            ..line
        },
        RetryLine {
            saved: None,
            ..line
        },
        RetryLine {
            saved: Some(ReferenceId(7)),
            ..line
        },
    ] {
        assert_eq!(Retry::<()>::new(4, true).observe(wrong), None);
    }
    let mut legacy = Retry::<()>::new(4, false);
    assert_eq!(legacy.observe(line), Some(false));
    assert_eq!(
        legacy.observe(RetryLine {
            same_input: false,
            ..line
        }),
        Some(false)
    );
    Ok(())
}

#[test]
fn partial_consent_is_specific_to_the_exact_missing_files_and_links() {
    let omitted = MissingPdf {
        work_id: 1,
        id: 2,
        name: "a.pdf".into(),
        sha256: Some("old".into()),
    };
    let review = |id, allow_partial, link| {
        Review::restore(
            "archive".into(),
            RestoreOptions {
                allow_partial,
                ..Default::default()
            },
            17,
            vec![MissingPdf {
                id,
                ..omitted.clone()
            }],
            vec![(link, 23)],
        )
    };
    let checked = review(2, false, 7);
    assert!(checked.accepts(&review(2, true, 7), 1));
    assert!(!checked.accepts(&review(3, true, 7), 1));
    assert!(!checked.accepts(&review(2, true, 8), 1));
    assert!(!checked.accepts(&review(2, true, 7), 0));
    assert!(!checked.permitted(false));
    assert!(checked.permitted(true));
    assert_eq!(checked.copy_bytes(30), 7);
    assert!(!checked.accepts(&Review::backup(17, vec![omitted]), 1));
}

#[test]
fn automatic_backups_retain_missing_hashes_but_manual_ones_only_record_copies()
-> Result<(), &'static str> {
    for kind in [
        CoverageKind::Automatic,
        CoverageKind::Manual,
        CoverageKind::Estimate,
        CoverageKind::Restore,
    ] {
        let mut coverage = Coverage::default();
        coverage
            .record(kind, true, None, Some("missing"))
            .ok_or("missing")?;
        coverage
            .record(kind, false, Some(5), Some("present"))
            .ok_or("present")?;
        assert_eq!(coverage.missing, 1);
        assert_eq!(coverage.external, u64::from(kind != CoverageKind::Restore));
        if matches!(kind, CoverageKind::Automatic | CoverageKind::Estimate) {
            assert_eq!(coverage.pdf_sizes, [0, 5]);
        } else {
            assert_eq!(coverage.pdf_sizes, [5]);
        }
        assert!(
            coverage
                .record(kind, false, Some(u64::MAX), Some("overflow"))
                .is_none()
        );
    }
    Ok(())
}

#[test]
fn pdf_lines_respect_columns_soft_hyphens_and_cjk() {
    let fold = |input: &str, join| {
        let mut out = String::new();
        let mut flow = Flow::new(join);
        for (i, ch) in input.chars().enumerate() {
            match flow.visit(i, ch, out.chars().next_back(), || Some(ch)) {
                Segment::Skip => continue,
                Segment::Space(_) => out.push(' '),
                Segment::RemoveHyphen => {
                    out.pop();
                }
                Segment::Append => {}
            }
            out.push(ch);
        }
        out
    };
    assert_eq!(fold("pre-\nprint", true), "preprint");
    assert_eq!(fold("pre-\nprint", false), "pre-print");
    assert_eq!(fold("x-\n5", true), "x- 5");
    assert_eq!(fold("a\u{ad}\nb", false), "ab");
    assert_eq!(fold("\u{6587}\n\u{732e}", false), "\u{6587}\u{732e}");
    assert_eq!(fold("a\n\u{c} b", true), "a\u{c}b");
}
