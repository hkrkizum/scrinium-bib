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

fn needs_refresh(src: &PdfSource, force: bool) -> bool {
    src.sha256.is_some() && (force || matches!(src.state, PdfState::Pending | PdfState::Processing))
}

fn index_file(
    db: &mut SqliteStore,
    src: &PdfSource,
    force: bool,
    stop: &AtomicBool,
    decode: Decoder,
) -> Result<(), Failure> {
    if !needs_refresh(src, force) {
        return Ok(());
    }
    if src.state != PdfState::Ready {
        db.index_pdf(src, PdfState::Processing, &[])
            .map_err(|_| Failure::Stale)?;
    }
    let bytes = db.pdf_bytes(src).map_err(|_| Failure::Stale)?;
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
    db.index_pdf(src, status, &pages)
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
        index_file(&mut db, &src, force, stop, decode)?;
    }
    Ok(())
}

/// A stable literal query does not open a writer or hash each PDF twice.
/// Index pending sources lazily, then let storage recheck the entire scope
/// if extraction occurred while other files could have been edited.
pub(crate) fn literal_with_refresh(
    path: &Path,
    ids: &[ReferenceId],
    term: &str,
    limit: usize,
    stop: &AtomicBool,
    mut progress: impl FnMut(usize, usize, &str),
    decode: Decoder,
) -> Result<PdfMatches, Failure> {
    if stop.load(Ordering::Acquire) {
        return Err(Failure::Stopped);
    }
    let mut writer = None;
    let db = SqliteStore::reader(path)?;
    let result =
        db.search_pdf_with_refresh::<Failure>(term, ids, limit, stop, |i, n, source| {
            progress(i, n, &source.attachment.name);
            if stop.load(Ordering::Acquire) {
                return Err(Failure::Stopped);
            }
            if !needs_refresh(source, false) {
                return Ok(false);
            }
            let db = match &mut writer {
                Some(db) => db,
                None => writer.insert(SqliteStore::open_existing(path)?),
            };
            index_file(db, source, false, stop, decode)?;
            Ok(true)
        })?;
    sorted(result)
}

pub(crate) fn literal(
    path: &Path,
    ids: &[ReferenceId],
    term: &str,
    limit: usize,
    stop: &AtomicBool,
) -> Result<PdfMatches, Failure> {
    let db = SqliteStore::reader(path)?;
    sorted(db.search_pdf_with_coverage(term, ids, limit, stop)?)
}

fn sorted(result: Option<PdfMatches>) -> Result<PdfMatches, Failure> {
    let mut output = result.ok_or(Failure::Stopped)?;
    output
        .hits
        .sort_by_key(|h| (h.work_id.0, h.attachment_id, h.page, h.range.start));
    Ok(output)
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_application::ReferenceStore;
    use reference_domain::{Bibliography, CitationKey, ReferenceKind};
    use reference_storage::{AttachmentMode, AttachmentRole};

    #[test]
    fn literal_search_extracts_pending_files_and_never_decodes_verified_ones()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite3");
        let mut library = SqliteStore::open(&path)?;
        let paper = Bibliography {
            kind: ReferenceKind::Report,
            title: "Study".to_string(),
            authors: vec![],
            year: None,
            container_title: None,
            doi: None,
            pmid: None,
            abstract_text: None,
            metadata: vec![],
        };
        let id = library
            .insert(&CitationKey::new("pdf").ok_or("key")?, &paper)?
            .ok_or("id")?;
        let pdf = dir.path().join("study.pdf");
        std::fs::write(&pdf, b"%PDF-1.5\nbody\n%%EOF")?;
        library.attach(id, &pdf, AttachmentRole::Main, AttachmentMode::External)?;
        let stop = AtomicBool::new(false);
        let search = |decode: Decoder| {
            literal_with_refresh(&path, &[id], "study", 10, &stop, |_, _, _| {}, decode)
        };
        let first = search(|_, _| Ok(vec!["study".to_owned()]))?;
        assert_eq!(first.hits.len(), 1);
        assert_eq!(first.files[0].state, PdfState::Ready);
        let warm = search(|_, _| Err(Decode::Stopped))?;
        assert_eq!(warm.hits, first.hits);
        std::fs::write(&pdf, b"%PDF-1.5\nnext\n%%EOF")?;
        let changed = search(|_, _| Ok(vec!["different text".to_owned()]))?;
        assert!(changed.hits.is_empty());
        assert_ne!(changed.files[0].sha256, first.files[0].sha256);
        Ok(())
    }
}
