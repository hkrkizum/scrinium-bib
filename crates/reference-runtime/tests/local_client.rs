//! This client has no entry point into the database, GPUI or a child process.
use reference_domain::{Bibliography, ReferenceKind};
use reference_runtime::services::{
    operations::{
        formatting::quarto::{Bibliography as Output, Published},
        libraries,
    },
    worker::{Command, Event, Worker},
};

#[test]
fn local_client_can_publish_and_detect_an_edit_before_writing()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = libraries::create(&dir.path().join("library.sqlite3"))?;
    let (worker, events) = Worker::local(db)?;
    let send = |command| worker.send(command).map_err(|_| "worker closed");
    let work = Bibliography {
        title: "Survey".into(),
        kind: ReferenceKind::Report,
        authors: vec![],
        year: Some(2026),
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: vec![],
    };
    send(Command::Register {
        key: "survey".into(),
        key_template: String::new(),
        work: work.clone(),
    })?;
    let Event::Registered(Ok(id)) = events.recv_blocking()? else {
        return Err("registration failed".into());
    };
    send(Command::Detail { generation: 1, id })?;
    let Event::Detail {
        result: Ok(Some(original)),
        ..
    } = events.recv_blocking()?
    else {
        return Err("missing detail".into());
    };
    let db = dir.path().join("library.sqlite3");
    let reviewed = Output::prepare(vec![*original.clone(), *original.clone()])?;
    assert_eq!(reviewed.works().len(), 1);
    let target = dir.path().join("out.json");
    assert_eq!(reviewed.publish(&db, &target, None)?, Published::Saved);
    let saved = std::fs::read(&target)?;
    let edit = Command::Edit {
        original: original.clone(),
        label: "survey".into(),
        work: Bibliography {
            title: "Revision".into(),
            ..work
        },
    };
    send(edit)?;
    assert!(matches!(events.recv_blocking()?, Event::Edited(Ok(_))));
    worker.shutdown().map_err(|_| "worker close failed")?;
    let changed = dir.path().join("changed.json");
    assert_eq!(reviewed.publish(&db, &changed, None), Err("paper-stale"));
    assert!(!changed.exists());
    assert_eq!(std::fs::read(target)?, saved);
    Ok(())
}
