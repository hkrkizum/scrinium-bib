use super::*;

#[test]
fn publication_requires_a_new_path_of_the_expected_kind() -> std::io::Result<()> {
    let temporary = tempfile::tempdir()?;
    let source = temporary.path().join("word-panel.docx");
    std::fs::File::create_new(&source)?;
    let new_doc = source.with_extension("output.docx");
    let bib = source.with_extension("bib");
    assert!(fresh(&source, &source, "docx").is_err());
    assert!(fresh(&new_doc, &source, "docx").is_err());
    assert!(fresh(&source, &new_doc, "docx").is_ok());
    assert!(fresh(&source, &bib, "docx").is_err());
    assert!(fresh(&source, &bib, "bib").is_ok());
    let odt = source.with_extension("odt");
    assert!(fresh(&odt, &new_doc, "odt").is_err());
    assert!(fresh(&odt, &odt, "odt").is_err());
    assert!(fresh(&odt, &source.with_extension("formatted.ODT"), "odt").is_ok());
    Ok(())
}

#[test]
fn interrupted_reads_retry_once_but_unavailable_projects_do_not() {
    assert!(transient(&Err(Failure::Missing)));
    assert!(transient(&Err(Failure::Label(projects::BUSY))));
    assert!(!transient(&Err(Failure::Label("project-unavailable"))));
    assert!(!transient(&Ok(None)));
}

#[test]
fn a_superseded_source_never_authorizes_a_save() -> std::io::Result<()> {
    let root = tempfile::tempdir()?;
    let file = root.path().join("draft.odt");
    let dest = root.path().join("copy.odt");
    std::fs::write(&file, "draft")?;
    let earlier = stamp(&file).map_err(std::io::Error::other)?;
    std::fs::write(&file, "draft revised")?;
    assert_eq!(
        check_destination(&file, earlier, Output::Odt, &dest),
        Err(Failure::Document(Error::Changed))
    );
    assert!(!dest.exists());
    Ok(())
}

#[test]
fn cancellation_during_the_retry_delay_suppresses_the_second_read() -> std::io::Result<()> {
    use std::{
        cell::Cell,
        future::ready,
        pin::pin,
        task::{Context, Poll, Waker},
    };
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("missing.docx");
    let cancelled = Cell::new(false);
    let request = Refresh {
        path: &file,
        target: None,
        rendering: Rendering {
            directory: dir.path().join("catalog"),
            style: "",
            revision: "",
            locale: "",
            warning: str::to_string,
        },
        baseline: None,
        verify: false,
        snapshot: None,
    };
    let mut job = pin!(request.run(
        || cancelled.get(),
        |delay| {
            assert_eq!(delay, Duration::from_millis(200));
            cancelled.set(true);
            ready(())
        },
    ));
    let mut context = Context::from_waker(Waker::noop());
    assert!(matches!(
        job.as_mut().poll(&mut context),
        Poll::Ready(Ok(None))
    ));
    assert!(cancelled.get());
    Ok(())
}
