//! Exercise the public service as a client without any desktop worker entry point.
#![cfg(unix)]
#[path = "../../../tests/fixtures/worker.rs"]
mod worker_fixture;

use reference_domain::{Bibliography, ReferenceId, ReferenceKind};
use reference_runtime::{
    config::changes,
    services::{
        child::WorkerProgram,
        committed::Indexing,
        operations::{
            close_library,
            files::{self, Action, AttachmentMode, AttachmentRole},
            libraries,
        },
        semantic::{self, Model, jobs::Change, pdf},
        worker::{Command, Event, Worker},
    },
};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

type Test<T = ()> = Result<T, Box<dyn std::error::Error>>;

fn setup(root: &Path) -> Test<(PathBuf, Indexing)> {
    fs::create_dir(root)?;
    let path = libraries::create(&root.join("library.sqlite3"))?;
    let worker = worker_fixture::install(root)?;
    let indexing = Indexing::new(WorkerProgram::from_path(worker)?);
    let mut model = Model::preset(5, root)?;
    model.automatic = true;
    model.include_pdf = true;
    fs::write(&model.model, b"fixture")?;
    fs::write(&model.tokenizer, b"fixture")?;
    indexing.inference(&path).install(
        &semantic::settings(&path)?,
        &model,
        &[],
        false,
        &AtomicBool::new(false),
        |_, _| {},
    )?;
    Ok((path, indexing))
}

fn submit(path: &Path, indexing: &Indexing) -> Test<ReferenceId> {
    let root = path.parent().ok_or("directory")?;
    let name = root.file_name().ok_or("name")?.to_string_lossy();
    let (worker, events) = Worker::local_with_indexing(path.to_owned(), indexing.clone())?;
    let work = Bibliography {
        title: format!("Study {name}"),
        kind: ReferenceKind::Report,
        authors: vec![],
        year: Some(2026),
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: vec![],
    };
    worker
        .send(Command::Register {
            key: "study".into(),
            key_template: String::new(),
            work,
        })
        .map_err(|_| "worker closed")?;
    let Event::Registered(Ok(id)) = events.recv_blocking()? else {
        return Err("registration".into());
    };
    drop(events);
    worker.shutdown().map_err(|_| "shutdown")?;
    let file = root.join("paper.pdf");
    fs::write(&file, format!("%PDF-1.7\n{name}\n%%EOF"))?;
    let action = Action::Add(vec![file], AttachmentRole::Main, AttachmentMode::External);
    let outcome = files::Session::default()
        .execute_with_indexing(path, Some(id), action, indexing)
        .map_err(|_| "attachment")?;
    assert!(outcome.changed);
    Ok(id)
}

fn wait_for(done: impl Fn() -> bool) -> Test {
    let start = Instant::now();
    while !done() {
        if start.elapsed() >= Duration::from_secs(15) {
            return Err("indexing timed out".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

fn check(path: &Path, id: ReferenceId, name: &str) -> Test {
    let usage = semantic::settings(path)?.usage;
    assert!(!usage.pending, "pending: {}", usage.failure);
    assert_eq!(usage.active, 2);
    let pages = pdf::literal(path, &[id], name, 5, &AtomicBool::new(false))?;
    assert_eq!(pages.hits.len(), 1);
    Ok(())
}

#[test]
fn closing_a_worker_and_cancelling_another_library_preserves_commits_and_recovery() -> Test {
    let dir = tempfile::tempdir()?;
    let first = dir.path().join("first");
    let (a, left) = setup(&first)?;
    let (b, right) = setup(&dir.path().join("second"))?;
    let notifications_a = changes::subscribe(&a);
    let notifications_b = changes::subscribe(&b);
    fs::write(first.join("blocked"), b"")?;
    let one = submit(&a, &left)?;
    // Leave the active group empty while a different library gets its ticket.
    left.schedule(&a, Change::Reconcile(0));
    wait_for(|| first.join("reading").exists())?;
    let two = submit(&b, &right)?;
    close_library(None, None)?;
    assert!(semantic::settings(&b)?.usage.pending);
    left.cancel(&a);
    drop(right);
    for (inbox, id) in [(notifications_a, one), (notifications_b, two)] {
        let batch = inbox.take();
        assert!(batch.papers.contains(&id));
        assert!(batch.attachments.contains(&id));
    }
    wait_for(|| semantic::settings(&b).is_ok_and(|s| s.usage.active == 2 && !s.usage.pending))?;
    check(&b, two, "second")?;
    assert!(semantic::settings(&a)?.usage.pending);
    assert_eq!(semantic::settings(&a)?.usage.failure, "cancelled");
    fs::remove_file(first.join("blocked"))?;
    left.schedule(&a, Change::Resume);
    wait_for(|| semantic::settings(&a).is_ok_and(|s| !s.usage.pending))?;
    check(&a, one, "first")
}

#[test]
fn shutdown_records_queued_changes_while_another_library_is_decoding() -> Test {
    const WRITER: &str = "SCRINIUM_INDEX_WRITER";
    if let Some(root) = std::env::var_os(WRITER) {
        let root = PathBuf::from(root);
        let (a, _) = setup(&root.join("first"))?;
        let (b, right) = setup(&root.join("second"))?;
        let disabled = libraries::create(&root.join("disabled.sqlite3"))?;
        let (reading, started) = std::sync::mpsc::channel();
        // Block inside this process so no orphan decoder survives its exit.
        let left = Indexing::with_decoder(WorkerProgram::unavailable(), move |_, stop| {
            reading.send(()).map_err(|_| pdf::Decode::Failed)?;
            wait_for(|| stop.load(std::sync::atomic::Ordering::Acquire))
                .map_err(|_| pdf::Decode::Failed)?;
            Err(pdf::Decode::Stopped)
        });
        submit(&a, &left)?;
        started.recv_timeout(Duration::from_secs(15))?;
        right.schedule(&b, Change::Resume);
        let id = submit(&b, &right)?;
        right.schedule(&disabled, Change::Paper(id));
        let (closed, done) = std::sync::mpsc::channel();
        let shutdown = std::thread::spawn(move || closed.send(close_library(None, None)).is_ok());
        done.recv_timeout(Duration::from_secs(5))??;
        assert!(shutdown.join().map_err(|_| "shutdown thread")?);
        assert!(semantic::settings(&a)?.usage.failure.is_empty());
        return Ok(());
    }

    let dir = tempfile::tempdir()?;
    let status = std::process::Command::new(std::env::current_exe()?)
        .env(WRITER, dir.path())
        .args([
            "--exact",
            "shutdown_records_queued_changes_while_another_library_is_decoding",
        ])
        .status()?;
    assert!(status.success());
    let disabled = semantic::settings(&dir.path().join("disabled.sqlite3"))?;
    assert!(disabled.model.is_none());
    assert!(!disabled.usage.pending);
    let root = dir.path().join("second");
    let b = root.join("library.sqlite3");
    assert!(semantic::settings(&b)?.usage.pending);
    let indexing = Indexing::new(WorkerProgram::from_path(root.join("worker"))?);
    indexing.schedule(&b, Change::Resume);
    wait_for(|| semantic::settings(&b).is_ok_and(|s| !s.usage.pending))?;
    check(&b, ReferenceId(1), "second")
}

#[test]
fn closing_retries_an_unrecorded_change_without_blocking_unrelated_libraries() -> Test {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("retry");
    let (path, indexing) = setup(&root)?;
    let sidecar = root.join("library.sqlite3.vectors.sqlite3");
    let backup = root.join("cache");
    fs::rename(&sidecar, &backup)?;
    fs::create_dir(&sidecar)?;
    let pause = semantic::jobs::foreground();
    let id = submit(&path, &indexing)?;
    let other = libraries::create(&dir.path().join("other.sqlite3"))?;
    let (worker, _) = Worker::local(other)?;
    close_library(Some(worker), None)?;
    assert!(close_library(None, None).is_err());
    assert!(close_library(None, None).is_err());
    fs::remove_dir(&sidecar)?;
    fs::rename(&backup, &sidecar)?;
    close_library(None, None)?;
    let usage = semantic::settings(&path)?.usage;
    assert!(usage.pending && usage.failure.is_empty());
    drop(pause);
    wait_for(|| semantic::settings(&path).is_ok_and(|s| !s.usage.pending))?;
    check(&path, id, "retry")
}

#[test]
fn unavailable_workers_never_fall_back_to_the_host_or_acknowledge_failed_work() -> Test {
    use reference_runtime::services::renderer::{self, Failure};
    let stop = AtomicBool::new(false);
    let disabled = WorkerProgram::unavailable();
    assert_eq!(
        renderer::extract_with_program(b"%PDF-1.7", &stop, disabled.clone()),
        Err(Failure::Worker)
    );
    let dir = tempfile::tempdir()?;
    let (path, _) = setup(&dir.path().join("third"))?;
    let unavailable = Indexing::new(disabled);
    submit(&path, &unavailable)?;
    wait_for(|| semantic::settings(&path).is_ok_and(|s| s.usage.failure == "worker"))?;
    let shown = semantic::settings(&path)?;
    assert!(shown.usage.pending);
    assert_eq!(shown.usage.active, 0);
    Ok(())
}

#[test]
fn cancelling_one_configuration_keeps_another_for_the_same_library() -> Test {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("shared");
    let (path, first) = setup(&root)?;
    let alternative =
        Indexing::with_decoder(WorkerProgram::from_path(root.join("worker"))?, |_, _| {
            Ok(vec!["Alternate extraction".into()])
        });
    let pause = semantic::jobs::foreground();
    let id = submit(&path, &first)?;
    alternative.schedule(&path, Change::Paper(id));
    first.cancel(&path);
    drop(pause);
    wait_for(|| semantic::settings(&path).is_ok_and(|s| s.usage.active == 2))?;
    let result = pdf::literal(&path, &[id], "alternate", 1, &AtomicBool::new(false))?;
    assert_eq!(result.hits.len(), 1);
    assert!(!root.join("reading").exists());
    Ok(())
}

#[test]
fn a_full_input_pipe_cannot_prevent_inference_cancellation() -> Test {
    use reference_domain::discovery::Method;
    use std::sync::{Arc, atomic::Ordering, mpsc};
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("stall");
    let (path, indexing) = setup(&root)?;
    fs::write(root.join("blocked"), b"")?;
    let stop = Arc::new(AtomicBool::new(false));
    let signal = stop.clone();
    let (send, received) = mpsc::channel();
    let thread = std::thread::spawn(move || {
        let plan = semantic::Plan {
            source: semantic::Corpus::Brief,
            method: Method::Semantic,
            term: "x".repeat(1024 * 1024),
            seeds: vec![],
        };
        let result = indexing
            .inference(&path)
            .run(&plan, &[], &signal, |_, _| {}, None);
        send.send(matches!(result, Err(semantic::Failure::Stopped)))
            .is_ok()
    });
    wait_for(|| root.join("reading").exists())?;
    stop.store(true, Ordering::Release);
    let cancelled = received.recv_timeout(Duration::from_secs(3));
    fs::remove_file(root.join("blocked"))?;
    assert!(thread.join().map_err(|_| "inference thread")?);
    assert!(cancelled?);
    Ok(())
}
