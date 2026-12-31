//! AT-04 records, reports and studies stay distinct through both screening rounds.
mod support;

use reference_application::{Library, ResearchError, ResearchStore, ReviewStore};
use reference_domain::{
    research::{Assessment, Decision, ProjectId, ProjectSpec, ReportId},
    review::{FullAssessment, FullDecision, SearchSpec},
};
use reference_storage::SqliteStore;
use support::{TestResult, fixtures};

fn setup(path: &std::path::Path, n: usize) -> TestResult<(SqliteStore, ProjectId, Vec<ReportId>)> {
    let mut lib = Library::new(SqliteStore::open(path)?);
    let [a, _, _] = fixtures()?;
    for i in 0..n {
        lib.register(&format!("{}{i}", a.id), &a.bibliography())?;
    }
    let project = lib
        .create_research_project(ProjectSpec::new("Trials", "Question").ok_or("fixture")?)?
        .id;
    let mut ids: Vec<_> = lib
        .list()?
        .iter()
        .filter_map(|r| ReportId::of(&r.citation_key))
        .collect();
    ids.sort();
    assert_eq!(lib.add_reports(project, &ids)?, n);
    drop(lib);
    Ok((SqliteStore::open_existing(path)?, project, ids))
}

fn search(source: &str) -> SearchSpec {
    SearchSpec {
        source: source.into(),
        query: "trial AND randomized".into(),
        date: "2024-02-29".into(),
        target: "title+abstract".into(),
        method: "literal".into(),
        model: String::new(),
        index_version: "1".into(),
        duplicate_reason: "Same report ID".into(),
    }
}

fn first(choice: Decision) -> TestResult<Assessment> {
    Assessment::new(choice, "Population").ok_or("first assessment".into())
}

fn full(decision: FullDecision) -> FullAssessment {
    FullAssessment {
        decision,
        reason: if decision == FullDecision::Exclude {
            "Protocol".into()
        } else {
            String::new()
        },
        note: "Read".into(),
        study: String::new(),
    }
}

#[test]
fn at04_two_searches_twenty_duplicate_records_twenty_included_reports_nineteen_studies()
-> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let (mut db, id, ids) = setup(&path, 100)?;
    let a = db.record_batch(id, &search("MEDLINE"), &ids[..60])?;
    let b = db.record_batch(id, &search("Scopus"), &ids[40..])?;
    assert_eq!(b.records.iter().filter(|r| r.duplicate).count(), 20);
    for (i, row) in db.members(id, None, 500)?.into_iter().enumerate() {
        if i < 70 {
            db.revise(&row.latest, Some(&first(Decision::Exclude)?))?;
            continue;
        }
        let next = db.revise(&row.latest, Some(&first(Decision::Include)?))?;
        let mut value = full(match i {
            70..72 => FullDecision::Unavailable,
            72..80 => FullDecision::Exclude,
            _ => FullDecision::Include,
        });
        if i >= 98 {
            value.study = "One trial".into();
        }
        db.screen_full(&next, None, &value)?;
    }
    drop(db);
    let db = SqliteStore::open_existing(&path)?;
    let review = db.review(id)?;
    assert_eq!(review.batches, [a, b]);
    let flow = review.flow(&db.members(id, None, 500)?);
    assert!(flow.consistent());
    assert_eq!(flow.records.len(), 120);
    assert_eq!(flow.duplicates, ids[40..60]);
    assert!(flow.manual.is_empty() && flow.inactive.is_empty());
    assert_eq!(flow.screened, ids);
    assert_eq!(flow.first_excluded, ids[..70]);
    assert_eq!(flow.first_reasons["Population"], ids[..70]);
    assert_eq!(flow.sought, ids[70..]);
    assert_eq!(flow.unavailable, ids[70..72]);
    assert_eq!(flow.assessed, ids[72..]);
    assert_eq!(flow.full_excluded, ids[72..80]);
    assert_eq!(flow.full_reasons["Protocol"], ids[72..80]);
    assert_eq!(flow.included, ids[80..]);
    assert_eq!(flow.studies, ids[80..99]);
    assert!(flow.full_pending.is_empty() && flow.first_pending.is_empty());
    let snapshot = dir.path().join("snapshot");
    db.automatic_backup(&snapshot)?;
    let restored = SqliteStore::restore_from(&snapshot, dir.path().join("restored"))?;
    let restored = SqliteStore::open_existing(restored.database)?;
    assert_eq!(restored.review(id)?, review);
    Ok(())
}

#[test]
fn blank_and_invalid_imports_leave_no_partial_batches() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let (mut db, project, ids) = setup(&path, 3)?;
    let a = ids[0];
    let mut invalid = search("Scopus");
    invalid.date = "2023-02-29".into();
    assert!(matches!(
        db.record_batch(project, &invalid, &[a]),
        Err(ResearchError::InvalidValue)
    ));
    assert!(db.record_batch(project, &search("  "), &[a]).is_err());
    assert!(
        db.record_batch(project, &search("Batch"), &[a, ReportId([0; 16])])
            .is_err()
    );
    let mut batch = search("Scopus");
    batch.duplicate_reason.clear();
    assert!(db.record_batch(project, &batch, &[a, a]).is_err());
    assert_eq!(db.review(project)?, Default::default());
    let zero = db.record_batch(project, &batch, &[])?;
    let first = db.record_batch(project, &batch, &[a])?;
    assert!(db.record_batch(project, &batch, &[a]).is_err());
    let repeat = db.record_batch(project, &search("Scopus"), &[a, ids[1], ids[1]])?;
    assert_eq!(
        repeat
            .records
            .iter()
            .map(|r| r.duplicate)
            .collect::<Vec<_>>(),
        [true, false, true]
    );
    let other = db
        .create_project(ProjectSpec::new("Separate", "").ok_or("project")?)?
        .id;
    assert!(db.record_batch(other, &batch, &[a]).is_err());
    db.enroll(other, &[a])?;
    assert!(!db.record_batch(other, &batch, &[a])?.records[0].duplicate);
    let members = db.members(project, None, 10)?;
    db.revise(&members[0].latest, None)?;
    assert!(db.record_batch(project, &search("Another"), &[a]).is_err());
    let review = db.review(project)?;
    assert_eq!(review.batches, [zero, first, repeat]);
    let flow = review.flow(&db.members(project, None, 10)?);
    assert_eq!(flow.manual, [ids[2]]);
    assert_eq!(flow.inactive, [a]);
    assert_eq!(flow.first_pending, ids[1..]);
    assert!(flow.consistent());
    Ok(())
}

#[test]
fn full_text_requires_current_title_acceptance_and_its_own_observed_revision() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let (mut db, id, ids) = setup(&path, 1)?;
    let mut other = SqliteStore::open_existing(&path)?;
    let joined = db.members(id, None, 1)?.remove(0).latest;
    let included = full(FullDecision::Include);
    assert!(db.screen_full(&joined, None, &included).is_err());
    let first_round = db.revise(&joined, Some(&first(Decision::Include)?))?;
    let mut rejected = full(FullDecision::Exclude);
    rejected.reason = "  ".into();
    assert!(db.screen_full(&first_round, None, &rejected).is_err());
    rejected.reason = "Protocol".into();
    rejected.study = "Trial".into();
    assert!(db.screen_full(&first_round, None, &rejected).is_err());
    let waiting = db.screen_full(&first_round, None, &full(FullDecision::Hold))?;
    assert!(waiting.recorded_at > 0);
    assert_eq!(
        db.review(id)?.flow(&db.members(id, None, 1)?).full_pending,
        ids
    );
    assert!(matches!(
        other.screen_full(&first_round, None, &included),
        Err(ResearchError::Conflict)
    ));
    let accepted = other.screen_full(&first_round, Some(waiting.revision), &included)?;
    assert!(matches!(
        db.screen_full(&first_round, Some(waiting.revision), &included),
        Err(ResearchError::Conflict)
    ));
    assert_eq!(db.review(id)?.current(&first_round), Some(&accepted));
    let changed = db.revise(&first_round, Some(&first(Decision::Exclude)?))?;
    assert!(matches!(
        other.screen_full(&first_round, Some(accepted.revision), &included),
        Err(ResearchError::Conflict)
    ));
    assert!(db.screen_full(&changed, None, &included).is_err());
    assert_eq!(db.review(id)?.current(&changed), None);
    assert!(
        db.review(id)?
            .flow(&db.members(id, None, 1)?)
            .included
            .is_empty()
    );
    db.revise(&changed, None)?;
    db.enroll(id, &ids)?;
    let rejoined = db.members(id, None, 1)?.remove(0).latest;
    let again = db.revise(&rejoined, Some(&first(Decision::Include)?))?;
    let review = db.review(id)?;
    assert_eq!(review.history, [waiting, accepted]);
    assert_eq!(review.current(&again), None);
    assert_eq!(review.flow(&db.members(id, None, 1)?).full_pending, ids);
    let new = db.screen_full(&again, None, &included)?;
    assert_eq!(db.review(id)?.current(&again), Some(&new));
    Ok(())
}
