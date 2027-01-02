//! Independent oracles for author ownership, project eligibility and import replay.
use proptest::{collection::vec, prelude::*};
use reference_domain::{
    Author, Bibliography, MetadataField, ReferenceId, ReferenceKind,
    project::{ProjectData, ProjectScope, ResearchSnapshot},
    reconcile::{self, Field, Selection},
    research::{
        Assessment, Decision, ProjectId, ProjectSpec, ReportId, ResearchAction, ResearchEvent,
        ResearchProject, ResearchRow,
    },
    review::{FullAssessment, FullDecision, FullEvent, Review},
    transfer::{History, Retry, RetryLine, Source, Status},
};
use std::collections::HashMap;

fn affiliation(author: usize, value: String) -> MetadataField {
    MetadataField {
        name: "affiliation".into(),
        value,
        author: Some(author),
    }
}

fn check_ownership(ranks: &[u8]) -> Result<(), TestCaseError> {
    let ids = 0..ranks.len();
    let mut order: Vec<_> = ids.clone().collect();
    order.sort_by_key(|&id| ranks[id]);
    if order.iter().copied().eq(ids.clone()) {
        order.reverse();
    }
    let author = |id| Author::Organization(format!("Group {id}"));
    let local = Bibliography {
        kind: ReferenceKind::Report,
        title: "Study".into(),
        year: None,
        authors: ids.clone().map(author).collect(),
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: ids
            .clone()
            .step_by(2)
            .map(|id| affiliation(id, format!("Local {id}")))
            .collect(),
    };
    let mut incoming = Bibliography {
        authors: order.iter().copied().map(author).collect(),
        metadata: order
            .iter()
            .enumerate()
            .map(|(slot, id)| affiliation(slot, format!("New {id}")))
            .collect(),
        year: Some(2026),
        ..local.clone()
    };

    // Even identities have a local value. Filling gaps may only add odd identities.
    let mut expected = local.clone();
    expected.year = incoming.year;
    for &id in &order {
        if id % 2 == 1 {
            expected.metadata.push(affiliation(id, format!("New {id}")));
        }
    }
    let blanks = reconcile::fill_blanks(&local, &incoming);
    prop_assert_eq!(reconcile::fill_missing(&local, &incoming), expected.clone());
    prop_assert_eq!(reconcile::apply(&local, &incoming, &blanks), Some(expected));

    // Invert the generated permutation independently of matching by name.
    let mut inverse = vec![0; order.len()];
    for (slot, &id) in order.iter().enumerate() {
        inverse[id] = slot;
    }
    let mut expected = incoming.clone();
    expected.metadata = ids
        .clone()
        .step_by(2)
        .map(|id| affiliation(inverse[id], format!("Local {id}")))
        .chain(incoming.metadata.iter().cloned())
        .collect();
    let mut fields = Selection::from([Field::Year, Field::Authors]);
    fields.extend(ids.map(Field::Metadata));
    prop_assert_eq!(reconcile::apply(&local, &incoming, &fields), Some(expected));

    incoming.authors.push(author(0));
    let ambiguous = Selection::from([Field::Year, Field::Authors]);
    prop_assert_eq!(reconcile::apply(&local, &incoming, &ambiguous), None);
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Pending,
    Excluded,
    Awaiting,
    Deferred,
    Unavailable,
    Rejected,
    Accepted(u8),
}

fn stage() -> impl Strategy<Value = Stage> {
    use self::Stage::*;
    prop_oneof![
        1 => Just(Pending), 1 => Just(Excluded), 1 => Just(Awaiting), 1 => Just(Deferred),
        1 => Just(Unavailable), 1 => Just(Rejected), 4 => (0..4u8).prop_map(Accepted),
    ]
}

fn report(index: usize) -> ReportId {
    ReportId([index as u8 + 1; 16])
}

fn project(stages: &[(Stage, bool)]) -> Result<ResearchSnapshot, TestCaseError> {
    use self::Stage::*;
    let id = ProjectId([1; 16]);
    let mut rows = Vec::new();
    let mut review = Review::default();
    for (i, &(state, _)) in stages.iter().enumerate() {
        let report = report(i);
        let revision = 2 * i as i64 + 2;
        let decision = match state {
            Pending => Decision::Hold,
            Excluded => Decision::Exclude,
            _ => Decision::Include,
        };
        let first = Assessment::new(decision, "Screened")
            .ok_or_else(|| TestCaseError::fail("invalid screening"))?;
        rows.push(ResearchRow {
            latest: ResearchEvent {
                project: id,
                report,
                revision,
                recorded_at: 0,
                action: ResearchAction::Screened(first),
            },
            work: ReferenceId(revision),
            title: format!("Report {i}"),
            year: None,
        });
        let mut record = |first, decision, study| {
            review.history.push(FullEvent {
                first,
                revision: review.history.len() as i64 + 1,
                recorded_at: 0,
                report,
                value: FullAssessment {
                    decision,
                    reason: if decision == FullDecision::Exclude {
                        "Ineligible".into()
                    } else {
                        String::new()
                    },
                    note: String::new(),
                    study: if study == 0 {
                        String::new()
                    } else {
                        format!("Study {study}")
                    },
                },
            });
        };
        // A superseded primary revision was accepted. An amended full decision
        // for this revision must also take precedence over the previous one.
        record(revision - 1, FullDecision::Include, 1);
        let (full, study) = match state {
            Pending | Excluded | Awaiting => continue,
            Deferred => (FullDecision::Hold, 0),
            Unavailable => (FullDecision::Unavailable, 0),
            Rejected => (FullDecision::Exclude, 0),
            Accepted(study) => (FullDecision::Include, study),
        };
        let previous = if full == FullDecision::Include {
            FullDecision::Exclude
        } else {
            FullDecision::Include
        };
        record(revision, previous, 0);
        record(revision, full, study);
    }
    ResearchSnapshot::new(ProjectData {
        project: ResearchProject {
            id,
            spec: ProjectSpec::new("Review", "")
                .ok_or_else(|| TestCaseError::fail("invalid project"))?,
        },
        review,
        content: rows.iter().map(|r| (r.latest.report, [0; 32])).collect(),
        rows,
        fields: vec![],
        views: vec![],
        cells: Default::default(),
        revisions: Default::default(),
    })
    .ok_or_else(|| TestCaseError::fail("invalid snapshot"))
}

fn check_project(stages: &[(Stage, bool)]) -> Result<(), TestCaseError> {
    use self::Stage::*;
    let snapshot = project(stages)?;
    let flow = snapshot.flow();
    let ids = |matches: fn(Stage) -> bool| {
        stages
            .iter()
            .enumerate()
            .filter(|(_, (s, _))| matches(*s))
            .map(|(i, _)| report(i))
            .collect::<Vec<_>>()
    };
    let sought = ids(|s| !matches!(s, Pending | Excluded));
    let accepted = ids(|s| matches!(s, Accepted(_)));
    let studies: Vec<_> = stages
        .iter()
        .enumerate()
        .filter(|(i, (s, _))| {
            matches!(s, Accepted(0))
                || matches!(s, Accepted(_)) && !stages[..*i].iter().any(|(prior, _)| prior == s)
        })
        .map(|(i, _)| report(i))
        .collect();
    prop_assert!(flow.consistent());
    prop_assert_eq!(flow.screened, ids(|_| true));
    prop_assert_eq!(flow.first_pending, ids(|s| s == Pending));
    prop_assert_eq!(flow.first_excluded, ids(|s| s == Excluded));
    prop_assert_eq!(&flow.sought, &sought);
    prop_assert_eq!(flow.full_pending, ids(|s| matches!(s, Awaiting | Deferred)));
    prop_assert_eq!(flow.unavailable, ids(|s| s == Unavailable));
    prop_assert_eq!(flow.assessed, ids(|s| matches!(s, Rejected | Accepted(_))));
    prop_assert_eq!(flow.full_excluded, ids(|s| s == Rejected));
    prop_assert_eq!(&flow.included, &accepted);
    prop_assert_eq!(flow.studies, studies);

    let allowed = stages
        .iter()
        .enumerate()
        .rev()
        .filter(|(_, (_, allow))| *allow)
        .map(|(i, _)| report(i))
        .collect::<Vec<_>>();
    for (scope, mut expected) in [
        (ProjectScope::Included, sought),
        (ProjectScope::Final, accepted),
    ] {
        expected.retain(|id| allowed.contains(id));
        let selected: Vec<_> = snapshot
            .select(scope, Some(&allowed))
            .into_iter()
            .map(|r| r.latest.report)
            .collect();
        prop_assert_eq!(selected, expected);
    }
    Ok(())
}

fn source(versions: &[(Option<ReferenceId>, bool)]) -> Source {
    // Directly search for a unique compatible current owner. A deleted owner
    // still counts as competing evidence.
    let Some(&(first, same)) = versions.first() else {
        return Source::Unseen;
    };
    let resolved = |owner: Option<ReferenceId>, exact| {
        owner.map_or(Source::Deleted, |id| Source::Linked(id, exact))
    };
    if versions.iter().all(|(id, _)| *id == first) {
        return resolved(first, same);
    }
    for (i, &(id, exact)) in versions.iter().enumerate() {
        if exact
            && !versions[..i].iter().any(|(prior, _)| *prior == id)
            && versions
                .iter()
                .all(|&(other, matches)| !matches || other == id)
        {
            return resolved(id, true);
        }
    }
    Source::Unresolved
}

fn check_retry(
    history: &[(usize, usize)],
    done: &[bool; 8],
    copies: bool,
) -> Result<(), TestCaseError> {
    let mut retry = Retry::new(done.len(), copies);
    let mut expected = HashMap::new();
    for (index, &(position, slot)) in history.iter().enumerate() {
        let first = !history[..index].iter().any(|&(row, _)| row == position);
        let owner = Some(ReferenceId(position as i64 + 1));
        let line = RetryLine {
            position,
            missing: !first || !done[position],
            same_input: true,
            status: Status::Existing,
            saved: owner,
            expected: owner,
        };
        let read = copies && !done[position];
        prop_assert_eq!(retry.observe(line), Some(read));
        if read {
            retry.inherit(position, slot, index);
            if !history[..index].contains(&(position, slot)) {
                expected.insert((position, slot), index);
            }
            for stale in [
                RetryLine {
                    saved: Some(ReferenceId(99)),
                    ..line
                },
                RetryLine {
                    same_input: false,
                    ..line
                },
                RetryLine {
                    missing: false,
                    ..line
                },
            ] {
                prop_assert_eq!(retry.observe(stale), None);
            }
        }
    }
    let pending = done
        .iter()
        .enumerate()
        .filter_map(|(row, &complete)| {
            let seen = history.iter().any(|&(pos, _)| pos == row);
            (!seen || !complete).then_some((row, seen))
        })
        .collect::<Vec<_>>();
    prop_assert_eq!(retry.pending().collect::<Vec<_>>(), pending);
    prop_assert_eq!(retry.into_receipts(), expected);
    Ok(())
}

proptest! {
    #[test]
    fn author_permutations_preserve_ownership_and_reject_ambiguity(ranks in vec(any::<u8>(), 2..14)) {
        check_ownership(&ranks)?;
    }

    #[test]
    fn only_current_decisions_reach_flow_and_filtered_scopes(stages in vec((stage(), any::<bool>()), 0..28)) {
        check_project(&stages)?;
    }

    #[test]
    fn reused_origins_require_one_current_match(
        versions in vec((proptest::option::of((1i64..5).prop_map(ReferenceId)), any::<bool>()), 0..22),
    ) {
        let mut history = History::default();
        for &(id, same) in &versions {
            history.observe(id, same);
        }
        prop_assert_eq!(history.resolve(), source(&versions));
    }

    #[test]
    fn retries_keep_newest_proof_per_slot_and_skip_completed_rows(
        history in vec((0usize..8, 0usize..4), 0..32),
        done in any::<[bool; 8]>(),
        copies in any::<bool>(),
    ) {
        check_retry(&history, &done, copies)?;
    }
}
