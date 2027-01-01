//! A short-lived client can leave as soon as both queues are drained.
use reference_domain::{Bibliography, ReferenceKind};
use reference_runtime::{
    config::changes,
    services::{
        operations::{close_library, libraries, updates::AutoRefresh},
        worker::{Command, Worker},
    },
};
use std::sync::mpsc;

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
                work: Bibliography {
                    title: format!("A study of {key}"),
                    kind: ReferenceKind::Report,
                    authors: vec![],
                    year: Some(2026),
                    container_title: None,
                    doi: None,
                    pmid: None,
                    abstract_text: None,
                    metadata: vec![],
                },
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
