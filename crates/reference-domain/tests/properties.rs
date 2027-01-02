//! The oracle deliberately uses direct scans and small finite sets.
use proptest::{collection::vec, prelude::*};
use reference_domain::{
    Bibliography, CitationKey, Reference, ReferenceId, ReferenceKind,
    attachment::{RecoverySource, recovery_sources},
    backup::{Coverage, CoverageKind},
    citation_id, citation_sites, citation_token,
    discovery::{Method, Passage, rank_scored},
    field, reconcile,
    research::ReportId,
    retention,
    review::Record,
    selection,
    transfer::{Action, conflicting_targets},
    worksheet::Evidence,
};
use std::collections::{BTreeSet, HashSet};

const ALPHABET: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

fn check_id(token: [u8; 16]) -> Result<(), &'static str> {
    let id = citation_id(token);
    let bits = token.map(|b| format!("{b:08b}")).join("") + "00";
    let mut expected = "r".to_owned();
    for i in (0..130).step_by(5) {
        let v = usize::from_str_radix(&bits[i..i + 5], 2).map_err(|_| "bad bits")?;
        expected.push(char::from(ALPHABET[v]));
    }
    if expected != id || citation_token(&id) != Some(token) {
        return Err("noncanonical ID");
    }
    let digit = usize::from(token[15] & 7) << 2;
    for padding in 1..=3 {
        let alternate = format!("{}{}", &id[..26], char::from(ALPHABET[digit | padding]));
        if citation_token(&alternate).is_some() {
            return Err("accepted nonzero padding");
        }
    }
    Ok(())
}

#[test]
fn every_byte_offset_and_noncanonical_final_digit() -> Result<(), &'static str> {
    for i in 0..16 {
        for b in 0..=255 {
            let mut token = [0; 16];
            token[i] = b;
            check_id(token)?;
        }
    }
    Ok(())
}

#[test]
fn only_a_confirmed_external_link_can_take_precedence_over_recovery() {
    for mask in 0..16 {
        let (consent, external, automatic, stored) =
            (mask & 1 != 0, mask & 2 != 0, mask & 4 != 0, mask & 8 != 0);
        let order: Vec<_> = recovery_sources(consent, external, automatic, stored).collect();
        assert_eq!(
            order.first() == Some(&RecoverySource::Original),
            consent && external
        );
        assert_eq!(order.len(), 1 + usize::from(consent && external));
        assert_eq!(
            order.last() == Some(&RecoverySource::Archive),
            !automatic && stored
        );
        assert_eq!(
            order.last() == Some(&RecoverySource::Rescue),
            automatic || !stored
        );
    }
}

fn work(title: &str, year: Option<i32>) -> Bibliography {
    Bibliography {
        kind: ReferenceKind::Report,
        title: title.into(),
        year,
        authors: vec![],
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: vec![],
    }
}

proptest! {
    #[test]
    fn unreviewed_scores_only_reorder_rows_with_a_finite_score(
        scores in vec(proptest::option::of(0u16..50), 0..30),
    ) {
        use reference_domain::analysis::{Point, priority};
        let points: Vec<_> = scores
            .iter()
            .map(|n| Point {
                priority: n.map(f32::from),
                ..Point::default()
            })
            .collect();
        let mut expected: Vec<_> = (0..scores.len()).filter(|&i| scores[i].is_some()).collect();
        expected.sort_by_key(|&i| std::cmp::Reverse(scores[i]));
        prop_assert_eq!(priority(&points), expected);
    }

    #[test]
    fn exclusions_and_assessments_require_nonblank_explanations(
        reason in "[a-zA-Z \\t\\n]{0,22}",
        blank in "[ \\t\\r\\n]{0,10}",
    ) {
        use reference_domain::{
            appraisal::Appraisal,
            research::{Assessment, Decision},
        };
        let observation = Appraisal::Risk {
            method: "manual".into(),
            version: "1".into(),
            target: "arm".into(),
            domain: "bias".into(),
            judgement: "high".into(),
            reason: reason.trim().into(),
        };
        prop_assert_eq!(observation.valid(), !reason.trim().is_empty());
        prop_assert_eq!(
            Assessment::new(Decision::Exclude, &reason).is_some(),
            observation.valid()
        );
        prop_assert!(Assessment::new(Decision::Exclude, &blank).is_none());
    }

    #[test]
    fn every_random_identity_has_one_encoding(token in any::<[u8;16]>()) {
        prop_assert_eq!(check_id(token), Ok(()));
    }

    #[test]
    fn unchanged_display_keeps_original_metadata(text in ".{0,16}[\\r\\n\\t]{0,4}.{0,16}") {
        let display = field::single_line(&text);
        prop_assert!(!display.contains(['\r', '\n', '\t']));
        prop_assert_eq!(field::field_value(&text, &display), text);
    }

    #[test]
    fn ordered_sites_keep_first_use_and_reject_local_repetition(
        groups in vec(vec(0u8..9, 0..5), 0..10),
    ) {
        let valid = groups
            .iter()
            .all(|g| !g.is_empty() && (0..g.len()).all(|i| !g[..i].contains(&g[i])));
        let input = groups
            .iter()
            .enumerate()
            .map(|(i, g)| (i as u64 + 1, g.clone()));
        let result = citation_sites::plan(input, |i| *i);
        prop_assert_eq!(result.is_some(), valid);
        if let Some(plan) = result {
            let mut unique = Vec::new();
            for id in groups.iter().flatten() {
                if !unique.contains(id) {
                    unique.push(*id);
                }
            }
            prop_assert_eq!(plan.first_use, unique);
            prop_assert_eq!(plan.groups, groups);
        }
    }

    #[test]
    fn publication_refuses_conflicting_snapshots(rows in vec((0i64..8, any::<bool>()), 1..30)) {
        let mut input = vec![];
        for &(i, other) in &rows {
            let key = CitationKey::new(format!("k{i}"))
                .ok_or_else(|| proptest::test_runner::TestCaseError::fail("key"))?;
            input.push(Reference {
                id: ReferenceId(i),
                citation_key: key,
                bibliography: work(if other { "v2" } else { "v1" }, None),
            });
        }
        let mut expected = Vec::new();
        let mut seen = HashSet::new();
        let mut conflict = false;
        for row in &input {
            if seen.insert(row.id) {
                expected.push(row.clone());
            } else if !expected.contains(row) {
                conflict = true;
            }
        }
        let actual = selection::distinct(&input).map(|v| v.into_owned());
        prop_assert_eq!(actual, (!conflict).then_some(expected));
    }

    #[test]
    fn filling_blanks_never_overwrites_a_known_value(
        local in proptest::option::of(1800i32..2100),
        incoming in 1800i32..2100,
    ) {
        let first = work("local", local);
        let second = work("incoming", Some(incoming));
        let got = reconcile::fill_missing(&first, &second);
        prop_assert_eq!(&got.title, "local");
        prop_assert_eq!(got.year, local.or(Some(incoming)));
        prop_assert_eq!(reconcile::fill_missing(&got, &second), got);
    }

    #[test]
    fn bulk_updates_reject_the_first_overlapping_read_or_write(
        rows in vec((0i64..6, 0usize..6), 0..24),
    ) {
        let actions = [
            Action::Skip,
            Action::Keep,
            Action::Update,
            Action::Reconcile,
            Action::Separate,
            Action::Insert,
        ];
        let expected = (0..rows.len()).find(|&i| {
            let (id, op) = rows[i];
            (1..=3).contains(&op)
                && rows[..i].iter().any(|&(other, prev)| {
                    id == other && (1..=3).contains(&prev) && (op > 1 || prev > 1)
                })
        });
        let input = rows
            .iter()
            .map(|&(id, op)| (Some(ReferenceId(id)), actions[op]));
        prop_assert_eq!(conflicting_targets(input), expected);
    }

    #[test]
    fn saturating_backup_counts_and_atomic_size_rejection(
        data in vec((any::<u64>(), any::<bool>()), 0..16),
    ) {
        let mut tracker = Coverage::default();
        let mut sum = 0u128;
        let mut count = 0;
        for (bytes, external) in data {
            let total = sum + u128::from(bytes);
            let accepted = tracker
                .record(CoverageKind::Manual, external, Some(bytes), Some("hash"))
                .is_some();
            prop_assert_eq!(accepted, total <= u128::from(u64::MAX));
            if accepted {
                sum = total;
                count += 1;
            }
            prop_assert_eq!(u128::from(tracker.bytes), sum);
            prop_assert_eq!(tracker.managed + tracker.external, count);
            prop_assert_eq!(tracker.pdf_sizes.len() as u64, count);
            prop_assert_eq!(tracker.pdf_hashes.len() as u64, count);
        }
    }

    #[test]
    fn backup_calendar_keeps_the_latest_in_each_distinct_period(
        mut days in vec(0u16..365, 0..50),
        counts in [0usize..6, 0usize..6, 0usize..6],
    ) {
        days.sort_unstable_by(|a, b| b.cmp(a));
        let periods: Vec<_> = days
            .iter()
            .map(|&n| [(2025, n), (2025, n / 7), (2025, n / 30)])
            .collect();
        let expected: Vec<_> = (0..periods.len())
            .map(|i| {
                i == 0
                    || (0..3).any(|k| {
                        let older: HashSet<_> = periods[..i].iter().map(|p| p[k]).collect();
                        !older.contains(&periods[i][k]) && older.len() < counts[k]
                    })
            })
            .collect();
        prop_assert_eq!(retention::retain_periods(&periods, counts), expected);
    }

    #[test]
    fn repeated_reports_keep_every_position_and_count_once(
        previous in vec(0u8..12, 0..10),
        batch in vec(0u8..12, 0..25),
    ) {
        let id = |n| ReportId([n; 16]);
        let before: BTreeSet<_> = previous.iter().copied().map(id).collect();
        let incoming: Vec<_> = batch.iter().copied().map(id).collect();
        let records = Record::identify(before, &incoming);
        prop_assert_eq!(records.len(), batch.len());
        for (i, r) in records.iter().enumerate() {
            prop_assert_eq!(r.report, incoming[i]);
            prop_assert_eq!(
                r.duplicate,
                previous.contains(&batch[i]) || batch[..i].contains(&batch[i])
            );
        }
    }

    #[test]
    fn evidence_uses_scalar_offsets_and_checks_both_quote_and_page(
        prefix in ".{0,18}",
        part in "[a-z]{1,10}",
        page in 2usize..1000,
    ) {
        let raw = format!("{prefix}\u{1f4da}{part}.");
        let start = prefix.chars().count() + 1;
        let mut e = Evidence {
            attachment_id: 1,
            sha256: "0".repeat(64),
            page,
            printed_page: None,
            range: Some(start..start + part.len()),
            quote: part,
            bounds: None,
        };
        prop_assert!(e.valid() && e.matches_page(Some((page, Some(&raw)))));
        prop_assert!(!e.matches_page(Some((page - 1, Some(&raw)))));
        e.quote = "X".repeat(e.quote.len());
        prop_assert!(!e.matches_page(Some((page, Some(&raw)))));
    }

    #[test]
    fn ranking_limits_never_change_the_winner_or_duplicate_a_report(
        input in vec((0i64..8, any::<bool>(), -10i8..10), 0..32),
        limit in 0usize..12,
    ) {
        let corpus: Vec<_> = input
            .iter()
            .map(|&(report, direct, score)| Passage {
                report,
                direct,
                text: if score > 0 { "test" } else { "other" },
                vector: None,
            })
            .collect();
        let scores: Vec<_> = input
            .iter()
            .map(|&(_, _, s)| Some(f64::from(s) / 10.))
            .collect();
        for method in [Method::Keywords, Method::Semantic, Method::Hybrid] {
            let all = rank_scored(method, "test", &scores, &corpus, corpus.len());
            let top = rank_scored(method, "test", &scores, &corpus, limit);
            prop_assert_eq!(top.as_slice(), &all[..limit.min(all.len())]);
            let mut unique = HashSet::new();
            for hit in top {
                let id = corpus[hit.index].report;
                prop_assert!(unique.insert(id));
                for i in [hit.semantic_index, hit.lexical_index]
                    .into_iter()
                    .flatten()
                {
                    prop_assert_eq!(corpus[i].report, id);
                }
            }
        }
    }
}

#[test]
fn all_import_permissions_protect_existing_records_and_file_only_retries() {
    use reference_domain::transfer::Decision;
    use reference_domain::transfer::Status::{
        Ambiguous, Changed, Existing, Invalid, KeyConflict, Merged, New, Trashed,
    };
    for state in [
        New,
        Existing,
        Changed,
        Ambiguous,
        Merged,
        Trashed,
        Invalid,
        KeyConflict,
    ] {
        for action in [
            Action::Skip,
            Action::Keep,
            Action::Insert,
            Action::Separate,
            Action::Update,
            Action::Reconcile,
        ] {
            for verified in [false, true] {
                for files in [false, true] {
                    let result = state.decision(action, verified, files);
                    let writes = matches!(result, Some(Decision::Update | Decision::MergeUpdate));
                    let approved = match action {
                        Action::Update => state == Changed,
                        Action::Reconcile => {
                            verified && matches!(state, Existing | Changed | Merged | Ambiguous)
                        }
                        _ => false,
                    };
                    assert_eq!(writes, approved && !files);
                    assert_eq!(
                        result == Some(Decision::MergeUpdate),
                        writes && state == Merged
                    );
                    let new_record = match action {
                        Action::Insert => state == New,
                        Action::Separate => matches!(state, Ambiguous | Merged | KeyConflict),
                        _ => false,
                    };
                    assert_eq!(result == Some(Decision::Add), new_record && !files);
                    if matches!(state, Invalid | Trashed) {
                        assert_eq!(result.is_some(), action == Action::Skip);
                    }
                }
            }
        }
    }
}
