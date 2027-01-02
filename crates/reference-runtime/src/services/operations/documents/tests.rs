#[cfg(unix)]
#[path = "../../../../../../tests/fixtures/worker.rs"]
mod worker_fixture;
use super::*;
use crate::services::word_pages::WorkerProgram;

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
            worker: WorkerProgram::unavailable(),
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

type Check<T = ()> = std::result::Result<T, Box<dyn std::error::Error>>;

// The project registry and the receipt store share the process configuration.
// Give this test its own directory without mutating the test runner environment.
fn isolated(check: impl FnOnce(&Path) -> Check) -> Check {
    const ROOT: &str = "SCRINIUM_TEST_DOCUMENTS";
    if let Some(root) = std::env::var_os(ROOT) {
        let root = Path::new(&root);
        assert_eq!(crate::config::config_dir(), root.join("config"));
        assert!(std::fs::read_dir(root)?.next().is_none());
        crate::services::research::samples::seed(&root.join("library.sqlite3"))?;
        check(root)?;
        std::fs::write(root.join("finished"), [])?;
    } else {
        let folder = tempfile::tempdir()?;
        let root = folder.path().canonicalize()?;
        let status = std::process::Command::new(std::env::current_exe()?)
            .arg("--exact")
            .arg(std::thread::current().name().ok_or("test name")?)
            .arg("--nocapture")
            .env(ROOT, &root)
            .env("SCRINIUM_CONFIG_DIR", root.join("config"))
            .status()?;
        assert!(status.success() && root.join("finished").exists());
    }
    Ok(())
}

fn receipts() -> PathBuf {
    crate::config::config_dir().join("submission-receipts")
}

fn manuscript(root: &Path, name: &str) -> Check<Target> {
    let db = root.join("library.sqlite3");
    let [alpha, _] = crate::services::research::samples::keys(&db)?;
    let mut odt = craft_odf::PackageWriter::new(craft_odf::mime::TEXT);
    let content = format!(
        r#"<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"><office:body><office:text><text:p>{name} [[cite:{alpha}]]</text:p></office:text></office:body></office:document-content>"#
    );
    odt.file("content.xml", "text/xml", content.as_bytes());
    let path = root.join(format!("{name}.odt"));
    std::fs::write(&path, odt.finish()?)?;
    projects::create_manuscript_with(
        &db,
        name,
        &path,
        reference_word_docx::draft::Syntax::Standard,
    )?;
    let updated = projects::publish(&db, name, &[ReferenceId(1)])?;
    Ok(Target::new(db, updated.catalog.active().ok_or("project")?.clone()).ok_or("target")?)
}

fn refresh(target: &Target) -> Refresh<'_> {
    let rendering = Rendering {
        worker: WorkerProgram::unavailable(),
        directory: crate::services::operations::formatting::catalog_dir(),
        style: "http://www.zotero.org/styles/nlm-citation-sequence",
        revision: "",
        locale: "en-US",
        warning: str::to_string,
    };
    Refresh {
        path: &target.path,
        target: Some(target),
        rendering,
        baseline: None,
        verify: false,
        snapshot: None,
    }
}

fn review(request: Refresh<'_>) -> Result<Reviewed> {
    request.inspect(|| false)?.ok_or(Failure::Missing)?.1
}

#[test]
fn headless_manuscript_refresh_reads_the_saved_position_without_touching_the_draft() -> Check {
    isolated(|root| {
        let target = manuscript(root, "Position")?;
        let source = std::fs::read(&target.path)?;
        let first = review(refresh(&target))?;
        assert_eq!(first.saved_position(), None);
        let position = history::Saved {
            page: 2,
            fraction: 0.25,
            zoom: history::Zoom::Percent(175),
            text_scale: 125,
        };
        position.save(&target.path)?;
        assert_eq!(review(refresh(&target))?.saved_position(), Some(position));
        assert_eq!(std::fs::read(&target.path)?, source);
        Ok(())
    })
}

#[test]
fn completion_preserves_both_warnings_when_the_requester_disappears() {
    let result = Ok(Published {
        path: PathBuf::from("review.docx"),
        rendering_unverified: true,
        privacy: Err(Failure::Missing),
    });
    let mut recipients = Vec::new();
    assert!(deliver(&result, |recipient, outcome| {
        recipients.push(recipient);
        if recipient == Recipient::Requester {
            return false;
        }
        let Ok(saved) = outcome else {
            return false;
        };
        assert_eq!(saved.path, Path::new("review.docx"));
        assert_eq!(saved.warnings(), [Warning::Rendering, Warning::Metadata]);
        true
    }));
    assert_eq!(recipients, [Recipient::Requester, Recipient::Application]);
}

#[test]
fn accepted_results_are_not_duplicated_and_rejections_are_not_lost() {
    let result = Ok(Published {
        path: PathBuf::from("review.docx"),
        rendering_unverified: false,
        privacy: Ok(Some("Creator".into())),
    });
    // A visible panel may replace its inline message during the next poll.
    for important in [result, Err(Failure::Missing)] {
        let mut recipients = Vec::new();
        assert!(deliver(&important, |recipient, _| {
            recipients.push(recipient);
            true
        }));
        assert_eq!(recipients, [Recipient::Requester, Recipient::Application]);
    }
    let ordinary = Ok(Published {
        path: PathBuf::from("review.docx"),
        rendering_unverified: false,
        privacy: Ok(None),
    });
    assert!(deliver(&ordinary, |recipient, _| {
        assert_eq!(recipient, Recipient::Requester);
        true
    }));
    let mut calls = 0;
    assert!(!deliver(&Err(Failure::Missing), |_, outcome| {
        calls += 1;
        assert!(matches!(outcome, Err(Failure::Missing)));
        false
    }));
    assert_eq!(calls, 2);
}

#[test]
fn mixed_manuscripts_create_neither_output_nor_receipt() -> Check {
    isolated(|root| {
        let a = manuscript(root, "A")?;
        let b = manuscript(root, "B")?;
        let (observed_a, preview_a) = refresh(&a).inspect(|| false)?.ok_or("A")?;
        let preview_a = preview_a?;
        let preview_b = review(refresh(&b))?;
        assert!(preview_a.source_current() && preview_b.source_current());
        let copy = root.join("mixed.odt");
        // Publishing takes no source or project arguments. Even a caller
        // mixing the remaining refresh hints cannot obtain a fresh approval.
        let mixed = Refresh {
            baseline: Some(&observed_a),
            snapshot: Some(&preview_b),
            verify: true,
            ..refresh(&a)
        };
        let result = review(mixed).and_then(|review| review.publish(Output::Odt, &copy));
        assert!(matches!(result, Err(Failure::Document(Error::Changed))));
        assert!(!copy.exists() && !receipts().exists());

        let output = root.join("correct.odt");
        assert!(
            !preview_a
                .publish(Output::Odt, &output)?
                .rendering_unverified
        );
        assert!(matches!(
            preview_a.publish(Output::Odt, &output),
            Err(Failure::Document(Error::Destination))
        ));
        let files = receipts().join(projects::fingerprint(&output)?);
        let receipt = std::fs::read_dir(files)?.next().ok_or("receipt")??;
        let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(receipt.path())?)?;
        assert_eq!(saved["source"], projects::fingerprint(&a.path)?);
        assert_ne!(saved["source"], projects::fingerprint(&b.path)?);
        let revision = preview_a.revision().ok_or("style revision")?;
        let style = &saved["edition"]["style"];
        assert_eq!(style["id"], revision.id);
        assert_eq!(style["revision"], revision.revision);
        assert_eq!(style["locale"], revision.locale);
        Ok(())
    })
}

#[test]
fn replacing_bytes_with_unchanged_metadata_rejects_both_copy_and_receipt() -> Check {
    isolated(|root| {
        let a = manuscript(root, "A")?;
        let preview = review(refresh(&a))?;
        let (modified, size) = stamp(&a.path)?;
        std::fs::write(&a.path, vec![0; size as usize])?;
        std::fs::File::options()
            .write(true)
            .open(&a.path)?
            .set_modified(modified)?;
        assert_eq!(stamp(&a.path)?, (modified, size));
        let copy = root.join("stale.odt");
        assert!(matches!(
            preview.publish(Output::Odt, &copy),
            Err(Failure::Document(Error::Changed))
        ));
        assert!(!copy.exists());
        assert!(!receipts().exists());
        Ok(())
    })
}

#[test]
fn changed_project_cannot_authorize_the_old_rendering() -> Check {
    isolated(|root| {
        let a = manuscript(root, "A")?;
        let preview = review(refresh(&a))?;
        projects::publish(a.database(), &a.name, &[ReferenceId(2)])?;
        let copy = root.join("stale.odt");
        assert!(matches!(
            preview.publish(Output::Odt, &copy),
            Err(Failure::Document(Error::Changed))
        ));
        assert!(!copy.exists());
        assert!(!receipts().exists());
        Ok(())
    })
}

#[cfg(unix)]
#[test]
fn selected_worker_gets_both_page_and_pdf_and_cannot_bypass_the_last_source_check() -> Check {
    use std::sync::atomic::AtomicBool;
    isolated(|root| {
        let target = manuscript(root, "Paper")?;
        let worker = worker_fixture::install(root)?;
        let (observed, first) = refresh(&target).inspect(|| false)?.ok_or("initial")?;
        let first = first?;
        let mut request = Refresh {
            baseline: Some(&observed),
            snapshot: Some(&first),
            verify: true,
            ..refresh(&target)
        };
        assert!(request.inspect(|| false)?.is_none());
        // With identical source and project metadata a different host still
        // requires a new proof and PDF renderer.
        request.rendering.worker = WorkerProgram::from_path(worker)?;
        let preview = review(request)?;
        let page = preview.book()?.page_at(0, &AtomicBool::new(false), false)?;
        assert_eq!(page.rgba, b"test");
        let pdf = |name: &str| preview.publish(Output::Pdf, &root.join(name));
        let first = pdf("first.pdf")?;
        assert!(!first.rendering_unverified);
        assert_eq!(std::fs::read(first.path)?, b"%PDF-1.7\nPaper\n%%EOF");
        std::fs::write(root.join("replace"), [])?;
        assert!(matches!(
            pdf("stale.pdf"),
            Err(Failure::Document(Error::Changed))
        ));
        assert!(!root.join("stale.pdf").exists());
        Ok(())
    })
}

#[test]
fn an_unavailable_worker_rejects_pages_and_pdf_but_preserves_the_native_copy() -> Check {
    use std::sync::atomic::AtomicBool;
    isolated(|root| {
        let target = manuscript(root, "Paper")?;
        let preview = review(refresh(&target))?;
        let page = preview.book()?.page_at(0, &AtomicBool::new(false), false);
        assert!(page.is_err_and(|e| e.kind() == io::ErrorKind::Unsupported));
        let pdf = root.join("unavailable.pdf");
        let result = preview.publish(Output::Pdf, &pdf);
        assert!(
            result.is_err_and(|e| e == Failure::PdfWorker(io::ErrorKind::Unsupported)
                && !e.invalidates_preview()
                && e.label() == crate::services::word_documents::label("pdf-error"))
        );
        assert!(!pdf.exists());
        assert!(!receipts().exists());
        let native = preview.publish(Output::Odt, &root.join("formatted.odt"))?;
        assert!(!native.rendering_unverified);
        Ok(())
    })
}

#[test]
fn identical_metadata_cannot_hide_a_changed_style_request() -> Check {
    isolated(|root| {
        let target = manuscript(root, "Paper")?;
        let (observed, first) = refresh(&target).inspect(|| false)?.ok_or("initial")?;
        let first = first?;
        let mut request = Refresh {
            baseline: Some(&observed),
            snapshot: Some(&first),
            ..refresh(&target)
        };
        assert!(request.inspect(|| false)?.is_none());
        request.rendering.revision = "replaced";
        assert!(matches!(
            review(request),
            Err(Failure::Label("style-replaced"))
        ));
        Ok(())
    })
}
