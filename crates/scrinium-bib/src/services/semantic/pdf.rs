//! Differential indexing. The caller supplies the renderer, never a cached file stamp.
use super::Failure;
use reference_application::pdf::{PdfMatches, PdfSource, PdfState};
use reference_domain::ReferenceId;
use reference_storage::SqliteStore;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) enum Decode {
    Stopped,
    Locked,
    Failed,
}
pub(crate) type Decoder = fn(&[u8], &AtomicBool) -> Result<Vec<String>, Decode>;

fn index_file(
    db: &mut SqliteStore,
    src: PdfSource,
    force: bool,
    stop: &AtomicBool,
    decode: Decoder,
) -> Result<(), Failure> {
    if src.sha256.is_none()
        || (!force && !matches!(src.state, PdfState::Pending | PdfState::Processing))
    {
        return Ok(());
    }
    if src.state != PdfState::Ready {
        db.index_pdf(&src, PdfState::Processing, &[])
            .map_err(|_| Failure::Stale)?;
    }
    let bytes = db.pdf_bytes(&src).map_err(|_| Failure::Stale)?;
    let decoded = decode(&bytes, stop);
    if stop.load(Ordering::Acquire) {
        return Err(Failure::Stopped);
    }
    let (status, pages) = match decoded {
        Ok(pages) => (PdfState::Ready, pages),
        Err(Decode::Locked) => (PdfState::Protected, vec![]),
        Err(Decode::Failed) => (PdfState::Failed, vec![]),
        Err(Decode::Stopped) => return Err(Failure::Stopped),
    };
    db.index_pdf(&src, status, &pages)
        .map_err(|_| Failure::Stale)
}

pub(crate) fn refresh(
    path: &Path,
    ids: &[ReferenceId],
    force: bool,
    stop: &AtomicBool,
    mut progress: impl FnMut(usize, usize, &str),
    decode: Decoder,
) -> Result<(), Failure> {
    if stop.load(Ordering::Acquire) {
        return Err(Failure::Stopped);
    }
    let mut db = SqliteStore::open_existing(path)?;
    let files = db.pdf_attachments(Some(ids))?;
    let n = files.len();
    for (i, file) in files.into_iter().enumerate() {
        if stop.load(Ordering::Acquire) {
            return Err(Failure::Stopped);
        }
        progress(i + 1, n, &file.name);
        let src = db.pdf_source(file.id).map_err(|_| Failure::Stale)?;
        if src.attachment != file {
            return Err(Failure::Stale);
        }
        index_file(&mut db, src, force, stop, decode)?;
    }
    Ok(())
}

pub(crate) fn literal(
    path: &Path,
    ids: &[ReferenceId],
    term: &str,
    limit: usize,
    stop: &AtomicBool,
) -> Result<PdfMatches, Failure> {
    let db = SqliteStore::open_existing(path)?;
    let mut output = db
        .search_pdf_with_coverage(term, ids, limit, stop)?
        .ok_or(Failure::Stopped)?;
    output
        .hits
        .sort_by_key(|h| (h.work_id.0, h.attachment_id, h.page, h.range.start));
    Ok(output)
}
