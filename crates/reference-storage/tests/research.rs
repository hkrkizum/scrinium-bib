//! AT-01: membership, decisions and audit history are local to a research project.
mod support;

use reference_application::{Library, ResearchError, ResearchStore, TrashEntry};
use reference_domain::research::{Assessment, Decision, ProjectSpec, ReportId, ResearchAction};
use reference_storage::{AttachmentMode, AttachmentRole, SqliteStore, StorageError};
use rusqlite::Connection;
use support::{TestResult, fixtures};

fn project(name: &str) -> TestResult<ProjectSpec> {
    ProjectSpec::new(name, "Question").ok_or("invalid fixture project".into())
}

fn decision(outcome: Decision, note: &str) -> TestResult<Assessment> {
    Assessment::new(outcome, note).ok_or("invalid fixture assessment".into())
}

fn reports(library: &Library<SqliteStore>) -> TestResult<Vec<ReportId>> {
    library
        .list()?
        .iter()
        .map(|work| ReportId::of(&work.citation_key).ok_or("missing public ID".into()))
        .collect()
}

#[test]
fn at01_two_projects_share_one_work_and_pdf_without_sharing_screening() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let [a, _, _] = fixtures()?;
    let work = library.register(&a.id, &a.bibliography())?;
    let pdf = dir.path().join("trial.pdf");
    std::fs::write(&pdf, b"%PDF-1.5\nbody\n%%EOF\n")?;
    let attached = SqliteStore::open_existing(&path)?.attach(
        work,
        &pdf,
        AttachmentRole::Main,
        AttachmentMode::Managed,
    )?;
    let original = library.list()?.remove(0);
    let report = reports(&library)?[0];
    let first = library.create_research_project(project("Exercise")?)?;
    let second = library.create_research_project(project("Sleep")?)?;
    assert_ne!(first.id, second.id);
    assert!(matches!(
        library.create_research_project(project(" Sleep ")?),
        Err(ResearchError::DuplicateName)
    ));
    assert_eq!(library.add_reports(first.id, &[report, report])?, 1);
    assert_eq!(library.add_reports(second.id, &[report])?, 1);
    let row = library.research_rows(first.id, None, 10)?.remove(0);
    let other = library.research_rows(second.id, None, 10)?.remove(0);
    assert_eq!(row.work, work);
    assert_eq!(other.work, work);
    let accepted = library.screen_report(&row.latest, decision(Decision::Include, "Primary")?)?;
    let excluded =
        library.screen_report(&other.latest, decision(Decision::Exclude, "Wrong outcome")?)?;
    assert_eq!(
        accepted.action,
        ResearchAction::Screened(decision(Decision::Include, "Primary")?)
    );
    assert_eq!(
        excluded.action,
        ResearchAction::Screened(decision(Decision::Exclude, "Wrong outcome")?)
    );
    assert_eq!(library.add_reports(first.id, &[report])?, 0);
    let mut corrected = original.bibliography.clone();
    corrected.title = "Corrected".into();
    library.edit_labeled(&original, &corrected, "Updated hint")?;
    drop(library);

    let mut reopened = Library::new(SqliteStore::open_existing(&path)?);
    assert_eq!(
        reopened.research_projects()?,
        [first.clone(), second.clone()]
    );
    for expected in [&accepted, &excluded] {
        let rows = reopened.research_rows(expected.project, None, 10)?;
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].title, "Corrected");
        assert_eq!(&rows[0].latest, expected);
    }
    let left = reopened.remove_report(&accepted)?;
    assert_eq!(left.action, ResearchAction::Removed);
    assert!(reopened.research_rows(first.id, None, 10)?.is_empty());
    assert_eq!(
        reopened.research_rows(second.id, None, 10)?[0].latest,
        excluded
    );
    assert_eq!(reports(&reopened)?, [report]);
    assert_eq!(
        reopened.research_history(first.id, report)?,
        [row.latest, accepted.clone(), left]
    );
    assert_eq!(reopened.add_reports(first.id, &[report])?, 1);
    assert_eq!(
        reopened.research_rows(first.id, None, 10)?[0].latest.action,
        ResearchAction::Joined
    );
    assert!(matches!(
        reopened.remove_report(&accepted),
        Err(ResearchError::Conflict)
    ));
    assert_eq!(reopened.research_history(first.id, report)?.len(), 4);
    assert!(attached.path.exists());
    assert_eq!(
        SqliteStore::open_existing(&path)?.attachments(work)?,
        [attached]
    );
    Ok(())
}

#[test]
fn membership_is_atomic_and_rechecks_identity_and_trash_before_writing() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("live");
    let mut lib = Library::new(SqliteStore::open(&path)?);
    let mut foreign = Library::new(SqliteStore::open(dir.path().join("foreign"))?);
    let [a, b, _] = fixtures()?;
    let id = lib.register(&a.id, &a.bibliography())?;
    assert_eq!(foreign.register(&a.id, &a.bibliography())?, id);
    let project = lib.create_research_project(project("Cohort")?)?;
    let report = reports(&lib)?[0];
    let wrong = reports(&foreign)?[0];
    assert!(matches!(
        lib.add_reports(project.id, &[report, wrong]),
        Err(ResearchError::NotFound)
    ));
    assert!(lib.research_history(project.id, report)?.is_empty());
    assert!(matches!(
        foreign.add_reports(project.id, &[wrong]),
        Err(ResearchError::NotFound)
    ));
    let second = lib.register(&b.id, &b.bibliography())?;
    let report_b = reports(&lib)?[1];
    lib.add_reports(project.id, &[report_b])?;
    let before = lib.research_rows(project.id, None, 1)?.remove(0);
    let mut writer = Library::new(SqliteStore::open_existing(&path)?);
    let changed = writer.screen_report(&before.latest, decision(Decision::Hold, "Pending")?)?;
    assert!(matches!(
        lib.screen_report(&before.latest, decision(Decision::Include, "")?),
        Err(ResearchError::Conflict)
    ));
    writer.move_to_trash(&[second])?;
    assert_eq!(lib.past_reports(project.id)?, [report_b]);
    assert!(lib.research_rows(project.id, None, 1)?.is_empty());
    assert!(matches!(
        lib.add_reports(project.id, &[report, report_b]),
        Err(ResearchError::NotFound)
    ));
    assert!(lib.research_history(project.id, report)?.is_empty());
    assert!(lib.remove_report(&changed).is_err());
    let receipt = TrashEntry {
        work_id: second,
        id: Connection::open(&path)?.query_row("SELECT id FROM trash", [], |r| r.get(0))?,
    };
    writer.restore(&[receipt])?;
    assert!(lib.past_reports(project.id)?.is_empty());
    assert_eq!(lib.research_rows(project.id, None, 1)?[0].latest, changed);
    writer.move_to_trash(&[second])?;
    assert_eq!(lib.past_reports(project.id)?, [report_b]);
    let receipt = TrashEntry {
        work_id: second,
        id: Connection::open(&path)?.query_row("SELECT id FROM trash", [], |r| r.get(0))?,
    };
    writer.delete_permanently(&[receipt])?;
    assert_eq!(lib.past_reports(project.id)?, [report_b]);
    assert_eq!(
        lib.research_history(project.id, report_b)?,
        [before.latest, changed]
    );
    assert!(lib.research_rows(project.id, None, 1)?.is_empty());
    assert!(lib.add_reports(project.id, &[report_b]).is_err());
    Ok(())
}

#[test]
fn a_merge_cannot_hide_an_enrolled_donor_even_after_the_pair_was_reviewed() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("live");
    let mut lib = Library::new(SqliteStore::open(&path)?);
    let [a, _, _] = fixtures()?;
    let keep = lib.register("keep", &a.bibliography())?;
    let donor = lib.register("donor", &a.bibliography())?;
    let mut store = SqliteStore::open_existing(&path)?;
    let pair = store
        .duplicate_scan()?
        .next_pair(&mut store, &Default::default())?
        .ok_or("missing pair")?;
    let id = |work| {
        pair.works()
            .iter()
            .find(|r| r.id == work)
            .and_then(|r| ReportId::of(&r.citation_key))
            .ok_or("missing report")
    };
    let project = lib.create_research_project(project("Exercise")?)?.id;
    lib.add_reports(project, &[id(donor)?])?;
    assert!(matches!(
        store.merge_duplicate(&pair, keep),
        Err(StorageError::ResearchMembership)
    ));
    let row = lib.research_rows(project, None, 10)?.remove(0);
    assert_eq!(row.work, donor);
    let screen = lib.screen_report(&row.latest, decision(Decision::Hold, "Read PDF")?)?;
    lib.add_reports(project, &[id(keep)?])?;
    assert!(matches!(
        store.merge_duplicate(&pair, keep),
        Err(StorageError::ResearchMembership)
    ));
    assert_eq!(lib.research_rows(project, None, 10)?.len(), 2);
    let removed = lib.remove_report(&screen)?;
    store.merge_duplicate(&pair, keep)?;
    assert_eq!(lib.research_rows(project, None, 10)?[0].work, keep);
    assert_eq!(
        lib.research_history(project, id(donor)?)?,
        [row.latest, screen, removed]
    );
    Ok(())
}

#[test]
fn a_hundred_reports_page_once_and_survive_both_backup_modes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("live");
    let mut lib = Library::new(SqliteStore::open(&path)?);
    let [a, _, _] = fixtures()?;
    for n in 0..100 {
        lib.register(&format!("report{n}"), &a.bibliography())?;
    }
    let mut ids = reports(&lib)?;
    let project = lib.create_research_project(project("Trials")?)?;
    assert_eq!(lib.add_reports(project.id, &ids)?, 100);
    let row = lib.research_rows(project.id, None, 1)?.remove(0);
    let revised = lib.screen_report(
        &row.latest,
        decision(Decision::Exclude, "Study population")?,
    )?;
    assert!(revised.recorded_at > 0);
    assert!(lib.research_rows(project.id, None, 0).is_err());
    assert!(lib.research_rows(project.id, None, u32::MAX).is_err());
    ids.sort();
    let store = SqliteStore::open_existing(&path)?;
    for limit in [0, 501, u32::MAX] {
        assert!(matches!(
            store.members(project.id, None, limit),
            Err(ResearchError::InvalidLimit)
        ));
    }
    for full in [false, true] {
        let snapshot = dir.path().join(format!("snapshot-{full}"));
        if full {
            store.full_backup(&snapshot, false, |_, _| {})?;
        } else {
            store.automatic_backup(&snapshot)?;
        }
        let copy =
            SqliteStore::restore_from(&snapshot, dir.path().join(format!("restore-{full}")))?;
        let restored = Library::new(SqliteStore::open_existing(copy.database)?);
        assert_eq!(
            restored.research_projects()?,
            std::slice::from_ref(&project)
        );
        let mut actual = Vec::new();
        for _ in 0..8 {
            let page = restored.research_rows(project.id, actual.last().copied(), 17)?;
            assert!(page.len() <= 17);
            if page.is_empty() {
                break;
            }
            actual.extend(page.into_iter().map(|r| r.latest.report));
        }
        assert_eq!(actual, ids);
        assert_eq!(
            restored.research_history(project.id, revised.report)?,
            [row.latest.clone(), revised.clone()]
        );
    }
    Ok(())
}

#[test]
fn project_reference_picker_searches_beyond_one_hundred_without_leaking_other_projects()
-> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("search");
    let mut lib = Library::new(SqliteStore::open(&path)?);
    let other = lib.create_research_project(project("Other")?)?.id;
    let project = lib.create_research_project(project("Review")?)?.id;
    let db = Connection::open(&path)?;
    db.execute_batch("BEGIN;
      WITH RECURSIVE n(x) AS (SELECT 1 UNION ALL SELECT x+1 FROM n WHERE x<106)
        INSERT INTO works(citation_key,kind,title) SELECT 'key'||x,'report','Study '||x FROM n;
      INSERT INTO research_events(project_id,token,action,note)
        SELECT research_projects.id,citation_ids.token,'join','' FROM research_projects CROSS JOIN citation_ids;
      COMMIT;")?;
    let rows = lib.research_rows(project, None, 200)?;
    let current = &rows[0].latest;
    let target = &rows[105];
    db.execute(
        "INSERT INTO authors(work_id,position,family,given_name) VALUES (?1,0,'Diaz','Rosa')",
        [target.work.0],
    )?;
    db.execute(
        "INSERT INTO authors(work_id,position,organization) VALUES (?1,1,'Study Group')",
        [target.work.0],
    )?;
    let reader = SqliteStore::reader(&path)?;
    let all = reader.reference_targets(current, "")?;
    assert_eq!(all.len(), 105);
    assert!(!all.contains(&current.report));
    assert_eq!(all[104], target.latest.report);
    for query in [
        "dIAz",
        "rosa STUDY",
        "group",
        &target.latest.report.citation_id(),
    ] {
        assert_eq!(
            reader.reference_targets(current, query)?,
            [target.latest.report]
        );
    }
    assert!(
        reader
            .reference_targets(current, &target.title)?
            .contains(&target.latest.report)
    );
    lib.remove_report(&target.latest)?;
    assert!(reader.reference_targets(current, "diaz")?.is_empty());
    let foreign = lib.research_rows(other, None, 1)?;
    assert_eq!(
        reader.reference_targets(&foreign[0].latest, "diaz")?,
        [target.latest.report]
    );
    lib.remove_report(current)?;
    assert!(reader.reference_targets(current, "").is_err());
    Ok(())
}
