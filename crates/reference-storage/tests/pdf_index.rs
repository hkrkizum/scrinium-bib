//! Differential indexing and literal, position-preserving PDF search.
mod support;
use reference_application::{
    ReferenceStore,
    pdf::{AttachmentMode as Mode, AttachmentRole as Role, PdfHit, PdfSource, PdfState as State},
};
use reference_domain::{CitationKey, ReferenceId};
use reference_storage::SqliteStore;
use std::{fs, path::Path};
use support::{TestResult, fixtures};

fn seed(path: &Path) -> TestResult<(SqliteStore, ReferenceId)> {
    let mut store = SqliteStore::open(path)?;
    let [work, _, _] = fixtures()?;
    let id = store
        .insert(
            &CitationKey::new(work.id.clone()).ok_or("key")?,
            &work.bibliography(),
        )?
        .ok_or("id")?;
    Ok((store, id))
}

#[test]
fn at05_hits_keep_original_offsets_and_do_not_cross_columns() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("source.pdf");
    fs::write(&file, b"%PDF-1.5\nbody\n%%EOF")?;
    let path = dir.path().join("library");
    let (mut db, work) = seed(&path)?;
    let pdf = db.attach(work, &file, Role::Main, Mode::Managed)?;
    let src = db.pdf_source(pdf.id)?;
    assert_eq!(src.state, State::Pending);
    assert_eq!(db.pdf_bytes(&src)?, fs::read(&file)?);
    db.index_pdf(&src, State::Processing, &[])?;
    drop(db);
    let mut db = SqliteStore::open(&path)?;
    let src = db.pdf_source(pdf.id)?;
    assert_eq!(src.state, State::Processing);
    let original = "\u{5fc3}\n\u{7406} E\u{fb03}ciency moder-\nate\nintensity.\u{c}Next column";
    db.index_pdf(
        &src,
        State::Ready,
        &[
            original.into(),
            "".into(),
            "moderate intensity, MODERATE intensity".into(),
        ],
    )?;
    let ready: PdfSource = db.pdf_source(pdf.id)?;
    assert_eq!(
        (ready.state, ready.pages, ready.blank_pages),
        (State::Ready, 3, 1)
    );
    let hits: Vec<PdfHit> = db.search_pdf("Moderate intensity", Some(&[work]), 10)?;
    assert_eq!(hits.len(), 3);
    assert_eq!(hits[0].page, 1);
    assert_eq!(hits[0].quote, "moder-\nate\nintensity");
    assert_eq!(hits[0].work_id, work);
    assert_eq!(hits[1].page, 3);
    assert_eq!(hits[2].page, 3);
    assert_eq!(db.search_pdf("efficiency", None, 1)?[0].range, 4..12);
    assert_eq!(db.search_pdf("\u{5fc3}\u{7406}", None, 1)?[0].range, 0..3);
    assert!(db.search_pdf("intensity. Next", None, 10)?.is_empty());
    assert!(db.search_pdf("moderate", Some(&[]), 10)?.is_empty());
    assert!(db.search_pdf("moderate", None, 0)?.is_empty());
    assert_eq!(db.search_pdf("moderate", None, 2)?.len(), 2);
    assert!(db.search_pdf("* OR \"", None, 10)?.is_empty());
    db.remove_attachment(&pdf)?;
    assert!(db.search_pdf("moderate", None, 5)?.is_empty());
    assert!(
        db.index_pdf(&ready, State::Ready, &["gone".into()])
            .is_err()
    );
    Ok(())
}

#[test]
fn changed_link_rejects_stale_results_and_distinguishes_unindexed_states() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("source.pdf");
    fs::write(&file, b"%PDF-1.5\nbody\n%%EOF")?;
    let (mut db, work) = seed(&dir.path().join("library"))?;
    let pdf = db.attach(work, &file, Role::Main, Mode::External)?;
    let src = db.pdf_source(pdf.id)?;
    for status in [State::Failed, State::Protected] {
        db.index_pdf(&src, status, &[])?;
        assert_eq!(db.pdf_source(pdf.id)?.state, status);
    }
    db.index_pdf(&src, State::Ready, &["  ".into()])?;
    assert_eq!(db.pdf_source(pdf.id)?.state, State::NoText);
    db.index_pdf(&src, State::Ready, &["literal text".into()])?;
    fs::write(&file, b"%PDF-1.5\nnext\n%%EOF")?;
    assert!(db.search_pdf("literal", None, 5)?.is_empty());
    assert!(db.index_pdf(&src, State::Ready, &["old".into()]).is_err());
    let fresh = db.pdf_source(pdf.id)?;
    assert_eq!(fresh.state, State::Pending);
    db.index_pdf(&fresh, State::Ready, &["replacement".into()])?;
    assert_eq!(db.search_pdf("replacement", None, 5)?.len(), 1);
    fs::remove_file(&file)?;
    assert_eq!(db.pdf_sources(None)?[0].state, State::Missing);
    assert!(db.search_pdf("replacement", None, 5)?.is_empty());
    Ok(())
}

#[test]
fn a_replaced_oversized_link_is_never_read_by_the_worker() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("source.pdf");
    fs::write(&file, b"%PDF-1.5\nbody\n%%EOF")?;
    let (mut db, work) = seed(&dir.path().join("library"))?;
    let pdf = db.attach(work, &file, Role::Main, Mode::External)?;
    let src = db.pdf_source(pdf.id)?;
    fs::OpenOptions::new()
        .write(true)
        .open(&file)?
        .set_len(256 * 1024 * 1024 + 1)?;
    assert_eq!(db.pdf_source(pdf.id)?.state, State::Failed);
    assert!(db.pdf_bytes(&src).is_err());
    Ok(())
}

#[test]
fn semantic_candidates_keep_raw_page_coordinates_and_reject_changed_files() -> TestResult {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("source.pdf");
    fs::write(&file, b"%PDF-1.5\nbody\n%%EOF")?;
    let (mut db, work) = seed(&dir.path().join("library"))?;
    let pdf = db.attach(work, &file, Role::Main, Mode::External)?;
    let src = db.pdf_source(pdf.id)?;
    assert!(db.semantic_pages(&[work])?.is_empty());
    let first = "\u{5fc3} e\u{301}\nData\u{c}Text";
    db.index_pdf(
        &src,
        State::Ready,
        &[first.into(), "  ".into(), "Other page".into()],
    )?;
    assert!(db.semantic_pages(&[])?.is_empty());
    assert!(db.semantic_pages(&[ReferenceId(work.0 + 1)])?.is_empty());
    let hits = db.semantic_pages(&[work, work])?;
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].page, 1);
    assert_eq!(hits[0].attachment_id, pdf.id);
    assert_eq!(hits[0].work_id, work);
    assert_eq!(hits[0].quote, first);
    assert_eq!(hits[0].range, 0..first.chars().count());
    assert_eq!(Some(&hits[0].sha256), src.sha256.as_ref());
    assert_eq!(hits[1].page, 3);
    let ready: PdfSource = db.pdf_source(pdf.id)?;
    assert_eq!(db.pdf_fragment(&ready, 1, 0..3)?.quote, "\u{5fc3} e");
    assert!(db.pdf_fragment(&ready, 2, 0..1).is_err());
    fs::write(&file, b"%PDF-1.5\nnext\n%%EOF")?;
    assert!(db.semantic_pages(&[work])?.is_empty());
    assert!(db.pdf_fragment(&ready, 3, 0..1).is_err());
    Ok(())
}

#[test]
fn streaming_search_stops_before_later_pages_and_rechecks_same_stamp_files() -> TestResult {
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("source.pdf");
    fs::write(&file, b"%PDF-1.5\nbody\n%%EOF")?;
    let (mut db, work) = seed(&dir.path().join("library"))?;
    let pdf = db.attach(work, &file, Role::Main, Mode::External)?;
    let src = db.pdf_source(pdf.id)?;
    db.index_pdf(&src, State::Ready, &["old body".into(), "two".into()])?;
    let stop = AtomicBool::new(false);
    let mut seen = Vec::new();
    let scan = db.visit_pdf_pages(&[work], &stop, |page| {
        seen.push(page.page);
        stop.store(true, Ordering::Release);
        Ok::<_, reference_storage::StorageError>(())
    })?;
    assert_eq!(seen, [1]);
    assert!(scan.is_none());
    stop.store(false, Ordering::Release);
    let mtime = file.metadata()?.modified()?;
    fs::write(&file, b"%PDF-1.5\nnext\n%%EOF")?;
    fs::File::options()
        .write(true)
        .open(&file)?
        .set_modified(mtime)?;
    let files = db
        .visit_pdf_pages(&[work], &stop, |page| {
            seen.push(page.page);
            Ok::<_, reference_storage::StorageError>(())
        })?
        .ok_or("stopped")?;
    assert_eq!(seen, [1]);
    assert_eq!(files[0].state, State::Pending);
    let literal = db
        .search_pdf_with_coverage("body", &[work], 5, &stop)?
        .ok_or("stopped")?;
    assert_eq!(files, literal.files);
    assert!(literal.hits.is_empty());
    Ok(())
}

#[test]
fn literal_refresh_shares_verified_coverage_and_rechecks_after_writes() -> TestResult {
    use reference_storage::StorageError;
    use std::sync::atomic::{AtomicBool, Ordering};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let (mut writer, work) = seed(&path)?;
    let reader = SqliteStore::reader(&path)?;
    let file = dir.path().join("original.pdf");
    fs::write(&file, b"%PDF-1.5\nbody\n%%EOF")?;
    let original = writer.attach(work, &file, Role::Main, Mode::External)?;
    writer.index_pdf(
        &writer.pdf_source(original.id)?,
        State::Ready,
        &["old".into()],
    )?;
    let second = dir.path().join("new.pdf");
    fs::write(&second, b"%PDF-1.5\nnew\n%%EOF")?;
    writer.attach(work, &second, Role::Supplement, Mode::External)?;
    let stop = AtomicBool::new(false);
    let mut calls = Vec::new();
    let result = reader
        .search_pdf_with_refresh::<Box<dyn std::error::Error>>(
            "old",
            &[work],
            10,
            &stop,
            |i, n, source| {
                calls.push((i, n, source.state));
                if source.state != State::Pending {
                    return Ok(false);
                }
                // During extraction an already checked link is replaced in place.
                fs::write(&file, b"%PDF-1.5\nnext\n%%EOF")?;
                writer.index_pdf(source, State::Ready, &["old".into()])?;
                Ok(true)
            },
        )?
        .ok_or("unexpected cancellation")?;
    assert_eq!(calls, [(1, 2, State::Ready), (2, 2, State::Pending)]);
    assert_eq!(result.files[0].state, State::Pending);
    assert_eq!(result.hits.len(), 1);
    assert_ne!(result.hits[0].attachment_id, original.id);
    let stopped =
        reader.search_pdf_with_refresh::<StorageError>("old", &[work], 10, &stop, |_, _, _| {
            stop.store(true, Ordering::Release);
            Ok(false)
        })?;
    assert!(stopped.is_none());
    Ok(())
}

/// Compare the former refresh + literal request with the combined query.
/// Supply a closed copy of the 150-paper snapshot and its flat PDF directory.
/// Migrations and path changes are confined to a private temporary copy.
#[cfg(target_os = "linux")]
#[test]
#[ignore = "opt-in measurement using local open-access papers"]
fn measure_warm_pdf_search() -> TestResult {
    use reference_storage::StorageError;
    use std::{env, sync::atomic::AtomicBool, time::Instant};

    fn reads() -> TestResult<u64> {
        let io = fs::read_to_string("/proc/self/io")?;
        Ok(io
            .lines()
            .find_map(|line| line.strip_prefix("rchar: "))
            .ok_or("missing rchar")?
            .parse()?)
    }

    let (Some(template), Some(directory)) = (
        env::var_os("SCRINIUM_OA_LIBRARY"),
        env::var_os("SCRINIUM_OA_PDFS"),
    ) else {
        eprintln!("Skipped: set SCRINIUM_OA_LIBRARY and SCRINIUM_OA_PDFS");
        return Ok(());
    };
    let directory = Path::new(&directory).canonicalize()?;
    let tmp = tempfile::tempdir()?;
    let path = tmp.path().join("study.sqlite3");
    fs::copy(template, &path)?;
    {
        let mut conn = rusqlite::Connection::open(&path)?;
        conn.pragma_update(None, "trusted_schema", false)?;
        let tx = conn.transaction()?;
        let files = tx
            .prepare("SELECT id,path FROM attachments WHERE mode='external'")?
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        assert_eq!(files.len(), 150);
        let mut bytes = 0u64;
        for (id, name) in files {
            let dest = directory.join(Path::new(&name).file_name().ok_or("filename")?);
            let meta = dest.symlink_metadata()?;
            assert!(meta.is_file());
            bytes += meta.len();
            tx.execute(
                "UPDATE attachments SET path=?1 WHERE id=?2",
                (dest.to_str().ok_or("utf8")?, id),
            )?;
        }
        eprintln!("{bytes} bytes in PDFs");
        tx.commit()?;
    }
    let db = SqliteStore::open_existing(&path)?;
    let files = db.pdf_attachments(None)?;
    assert_eq!(files.len(), 150);
    let ids = files.iter().map(|f| f.work_id).collect::<Vec<_>>();
    let stop = AtomicBool::new(false);
    let search = |before: bool| -> TestResult<_> {
        let read = reads()?;
        let start = Instant::now();
        if before {
            for file in db.pdf_attachments(Some(&ids))? {
                let source = db.pdf_source(file.id)?;
                assert_eq!(file, source.attachment);
                assert_eq!(source.state, State::Ready);
            }
        }
        let result = if before {
            db.search_pdf_with_coverage("depression", &ids, 1000, &stop)?
        } else {
            db.search_pdf_with_refresh::<StorageError>(
                "depression",
                &ids,
                1000,
                &stop,
                |_, _, src| {
                    assert_eq!(src.state, State::Ready);
                    Ok(false)
                },
            )?
        }
        .ok_or("stopped")?;
        let elapsed = start.elapsed().as_micros();
        let read = reads()? - read;
        let pages = result.files.iter().map(|f| f.pages).sum::<usize>();
        eprintln!(
            "before={before} elapsed_us={elapsed} rchar={read} files={} pages={pages} hits={}",
            result.files.len(),
            result.hits.len()
        );
        assert_eq!((result.files.len(), pages), (150, 2126));
        assert!(!result.hits.is_empty());
        Ok(result)
    };
    for before in [true, false, true] {
        let first = search(before)?;
        let other = search(!before)?;
        assert!(first.files == other.files);
        assert!(first.hits == other.hits);
    }
    Ok(())
}
