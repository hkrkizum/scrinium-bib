//! A short-lived client can leave as soon as both queues are drained.
use reference_domain::{Bibliography, Reference, ReferenceKind};
use reference_runtime::{
    config::changes,
    services::{
        operations::{
            close_library,
            duplicates::{Action, Review},
            formatting::quarto,
            libraries,
            updates::{self, AutoRefresh, Change, Problem, Report},
        },
        publishing::{
            Source,
            projects::{self, Setting, Stage},
        },
        research,
        worker::{Command, Event, Worker},
    },
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::mpsc,
    time::Duration,
};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn study(title: &str) -> Bibliography {
    Bibliography {
        title: title.into(),
        kind: ReferenceKind::Report,
        authors: vec![],
        year: Some(2026),
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: vec![],
    }
}

#[test]
fn closing_the_last_view_flushes_the_last_commit_to_the_observer()
-> Result<(), Box<dyn std::error::Error>> {
    let temp = tempfile::tempdir()?;
    let path = libraries::create(&temp.path().join("library.sqlite3"))?;
    let (worker, events) = Worker::local(path.clone())?;
    drop(events);
    let commits = changes::subscribe(&path);
    let (send, reports) = mpsc::channel();
    let refresh = AutoRefresh::start(&path, move |result| {
        let _ = send.send((result, commits.take().papers.len()));
    })?;
    for key in ["first", "second"] {
        worker
            .send(Command::Register {
                key: key.to_owned(),
                key_template: String::new(),
                work: study(&format!("A study of {key}")),
            })
            .map_err(|_| "worker closed")?;
    }
    close_library(Some(worker), Some(refresh))?;
    let mut seen = 0;
    for (result, count) in reports.try_iter() {
        assert!(result.is_ok_and(|rows| rows.is_empty()));
        seen += count;
    }
    assert_eq!(seen, 2);
    assert!(matches!(
        reports.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    Ok(())
}

fn register(path: &Path, key: &str, work: Bibliography) -> Test<Reference> {
    let (worker, events) = Worker::local(path.to_owned())?;
    worker
        .send(Command::Register {
            key: key.into(),
            key_template: String::new(),
            work,
        })
        .map_err(|_| "registration failed")?;
    close_library(Some(worker), None)?;
    let Event::Registered(Ok(id)) = events.recv_blocking()? else {
        return Err("missing reference".into());
    };
    research::records(path, &[id])
        .map_err(|_| "missing reference")?
        .pop()
        .ok_or_else(|| "missing reference".into())
}

fn edit_and_close(path: &Path, record: Reference, refresh: AutoRefresh) -> Test {
    let (worker, events) = Worker::local(path.to_owned())?;
    drop(events);
    worker
        .send(Command::Edit {
            label: record.citation_key.label().into(),
            original: Box::new(record),
            work: study("Corrected title"),
        })
        .map_err(|_| "edit failed")?;
    close_library(Some(worker), Some(refresh))?;
    Ok(())
}

fn track(path: &Path, record: &Reference) -> Test<PathBuf> {
    let tracked = path.with_file_name("tracked.json");
    let export = quarto::Bibliography::prepare(vec![record.clone()])?;
    assert_eq!(
        export.publish(path, &tracked, Some(Source::Fixed(vec![record.id.0])))?,
        quarto::Published::Tracked
    );
    Ok(tracked.canonicalize()?)
}

fn project(path: &Path, name: &str, record: &Reference, setting: Setting) -> Test<PathBuf> {
    let output = path.with_file_name(format!("{name}.json"));
    let export = quarto::Bibliography::prepare(vec![record.clone()])?;
    projects::create(path, name, &output, export.export().format())?;
    let catalog = projects::publish(path, name, &[record.id])?.catalog;
    projects::configure(path, catalog.active().ok_or("missing project")?, setting)?;
    Ok(output.canonicalize()?)
}

fn subscribe(path: &Path) -> Test<(AutoRefresh, mpsc::Receiver<Report>)> {
    let (sender, reports) = mpsc::channel();
    let refresh = AutoRefresh::start(path, move |result| {
        // An observer may disconnect before the last batch finishes.
        let _ = sender.send(result);
    })?;
    Ok((refresh, reports))
}

fn watch(path: &Path) -> Test<(AutoRefresh, mpsc::Receiver<Report>)> {
    let (refresh, reports) = subscribe(path)?;
    // Separate startup catch-up from the commit that must wake the subscriber.
    let initial = reports
        .recv_timeout(Duration::from_secs(10))?
        .map_err(|_| "catch-up failed")?;
    assert!(
        initial
            .iter()
            .all(|row| row.result == Ok(Change::Unchanged))
    );
    Ok((refresh, reports))
}

#[test]
fn closing_after_edit_reports_each_destination_and_respects_project_consent() -> Test {
    let temp = tempfile::tempdir()?;
    let path = libraries::create(&temp.path().join("db.sqlite3"))?;
    let record = register(&path, "first", study("First title"))?;
    let other = register(&path, "other", study("Other title"))?;
    let tracked = track(&path, &record)?;
    let external = project(&path, "External", &record, Setting::Auto(true))?;
    let manual = project(&path, "Manual", &record, Setting::Auto(false))?;
    let proof = project(&path, "Proof", &record, Setting::Stage(Stage::Proof))?;
    let archive = project(&path, "Archive", &record, Setting::Stage(Stage::Archived))?;
    let auto = project(&path, "Auto", &record, Setting::Auto(true))?;
    project(&path, "Other", &other, Setting::Auto(true))?;
    let original = fs::read(&auto)?;
    let (refresh, reports) = watch(&path)?;
    fs::write(&external, "external edit")?;
    edit_and_close(&path, record, refresh)?;
    for output in [&tracked, &auto] {
        assert!(
            fs::read_to_string(output)?.contains("Corrected title"),
            "{output:?}"
        );
    }
    for output in [&manual, &proof, &archive] {
        assert_eq!(fs::read(output)?, original);
    }
    assert_eq!(fs::read_to_string(&external)?, "external edit");
    let rows = reports.try_recv()?.map_err(|_| "refresh failed")?;
    assert_eq!(rows.len(), 5);
    for (target, result) in [
        (tracked, Ok(Change::Updated)),
        (auto, Ok(Change::Updated)),
        (manual, Ok(Change::NeedsReview)),
        (proof, Ok(Change::NeedsReview)),
        (external, Err(Problem::ExternalEdit)),
    ] {
        assert!(
            rows.iter()
                .any(|row| row.target == target && row.result == result),
            "{rows:?}"
        );
    }
    assert!(matches!(
        reports.try_recv(),
        Err(mpsc::TryRecvError::Disconnected)
    ));
    Ok(())
}

#[test]
fn duplicate_merge_refreshes_the_survivor_and_leaves_the_donor_for_repair() -> Test {
    let temp = tempfile::tempdir()?;
    let path = libraries::create(&temp.path().join("db.sqlite3"))?;
    let first = register(&path, "first", study("Same title"))?;
    let mut extra = first.bibliography.clone();
    extra.doi = Some("10.1000/extra".into());
    let second = register(&path, "second", extra)?;
    let keep = project(&path, "Survivor", &first, Setting::Auto(true))?;
    let donor = project(&path, "Donor", &second, Setting::Auto(true))?;
    let original = fs::read(&donor)?;
    let mut review = Review::default();
    review.perform(&path, Action::Again)?;
    review.keeper = Some(0);
    let (refresh, reports) = watch(&path)?;
    assert_eq!(review.perform(&path, Action::Merge)?, "saved");
    close_library(None, Some(refresh))?;
    assert!(fs::read_to_string(&keep)?.contains("10.1000/extra"));
    assert_eq!(fs::read(&donor)?, original);
    let rows = reports.try_recv()?.map_err(|_| "refresh failed")?;
    assert_eq!(rows.len(), 2);
    assert!(
        rows.iter()
            .any(|row| row.target == keep && row.result == Ok(Change::Updated))
    );
    assert!(
        rows.iter()
            .any(|row| row.target == donor && row.needs_attention())
    );

    // No subscriber was present for undo. Startup must catch up before exit.
    assert_eq!(review.perform(&path, Action::Undo)?, "undone");
    let (refresh, reports) = subscribe(&path)?;
    close_library(None, Some(refresh))?;
    let rows = reports.try_recv()?.map_err(|_| "catch-up failed")?;
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|row| !row.needs_attention()));
    assert!(!fs::read_to_string(&keep)?.contains("10.1000/extra"));
    assert_eq!(fs::read(&donor)?, original);
    Ok(())
}

#[test]
fn a_project_with_several_changed_members_is_checked_once_and_ignores_pdfs() -> Test {
    let temp = tempfile::tempdir()?;
    let path = libraries::create(&temp.path().join("db.sqlite3"))?;
    let a = register(&path, "a", study("Study A"))?;
    let b = register(&path, "b", study("Study B"))?;
    let output = project(&path, "Paper", &a, Setting::Auto(true))?;
    projects::publish(&path, "Paper", &[b.id])?;
    let batch = changes::Batch {
        papers: [a.id, b.id].into(),
        ..Default::default()
    };
    let checked = updates::refresh(&path, &batch).map_err(|_| "check failed")?;
    assert_eq!(checked.len(), 1);
    assert_eq!(checked[0].target, output);
    assert_eq!(checked[0].result, Ok(Change::Unchanged));
    let pdf = changes::Batch {
        attachments: [a.id].into(),
        ..Default::default()
    };
    assert!(updates::refresh(&path, &pdf).is_ok_and(|rows| rows.is_empty()));
    Ok(())
}

#[test]
fn a_broken_catalog_reports_both_the_enumeration_error_and_the_blocked_link() -> Test {
    let temp = tempfile::tempdir()?;
    let path = libraries::create(&temp.path().join("db.sqlite3"))?;
    let record = register(&path, "first", study("First title"))?;
    let tracked = track(&path, &record)?;
    let project = project(&path, "Paper", &record, Setting::Auto(true))?;
    let original = fs::read(&tracked)?;
    fs::write(projects::published_file(&path)?, "invalid")?;
    let (refresh, reports) = subscribe(&path)?;
    // Consume both startup notices before the write. A slow CI machine
    // can otherwise generate two distinct batches for the same path.
    assert!(matches!(
        reports.recv_timeout(Duration::from_secs(10))?,
        Err(Problem::Registry)
    ));
    let initial = reports
        .recv_timeout(Duration::from_secs(10))?
        .map_err(|_| "no link receipt")?;
    assert_eq!(initial.len(), 1);
    assert_eq!(initial[0].target, tracked);
    edit_and_close(&path, record, refresh)?;
    let mut failed = false;
    let mut checked = Vec::new();
    for report in reports.try_iter() {
        match report {
            Ok(rows) => checked.extend(rows),
            Err(Problem::Registry) => failed = true,
            Err(error) => return Err(format!("{error:?}").into()),
        }
    }
    assert!(failed);
    assert_eq!(checked.len(), 1);
    assert_eq!(checked[0].target, tracked);
    assert_eq!(checked[0].result, Err(Problem::Registry));
    assert_eq!(fs::read(&tracked)?, original);
    assert_eq!(fs::read(&project)?, original);
    Ok(())
}

#[test]
fn a_subscription_does_not_follow_a_replacement_database_at_the_same_path() -> Test {
    let temp = tempfile::tempdir()?;
    let path = libraries::create(&temp.path().join("db.sqlite3"))?;
    let record = register(&path, "a", study("First title"))?;
    let link = track(&path, &record)?;
    let project = project(&path, "Project", &record, Setting::Auto(true))?;
    let before = [fs::read(&link)?, fs::read(&project)?];
    let (refresh, reports) = watch(&path)?;
    let original = path.with_file_name("original.sqlite3");
    fs::rename(&path, &original)?;
    fs::copy(&original, &path)?;
    edit_and_close(&path, record, refresh)?;
    assert!(matches!(reports.recv()?, Err(Problem::Library)));
    assert_eq!([fs::read(&link)?, fs::read(&project)?], before);
    Ok(())
}
