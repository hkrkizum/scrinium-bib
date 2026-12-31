//! Only one attachment is decoded at a time. The database is unlocked during decoding.
use super::*;
use crate::ui::viewer::{self, Failure};
use reference_storage::{PdfSource, PdfState};
use std::sync::atomic::{AtomicBool, Ordering};

#[cfg(test)]
mod tests {
    use super::*;
    use reference_application::ReferenceStore;
    use reference_storage::{AttachmentMode, AttachmentRole};
    #[test]
    fn cancel_mid_file_and_retry_only_missing_work() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let file = dir.path().join("source.pdf");
        std::fs::write(&file, b"%PDF-1.4\n%%EOF")?;
        let path = dir.path().join("db");
        crate::ui::document_samples::seed(&path)?;
        let mut db = SqliteStore::open_existing(&path)?;
        let id = db.list()?[0].id;
        let a = db.attach(id, &file, AttachmentRole::Main, AttachmentMode::External)?;
        let cancel = AtomicBool::new(false);
        let src = db.pdf_source(a.id)?;
        assert!(
            index_file(&mut db, src, false, &cancel, |_, flag| {
                flag.store(true, Ordering::Release);
                Err(Failure::Stopped)
            })
            .is_err()
        );
        let src = db.pdf_source(a.id)?;
        assert_eq!(src.state, PdfState::Processing);
        cancel.store(false, Ordering::Release);
        let ready = index_file(&mut db, src, false, &cancel, |_, _| {
            Ok(vec![String::new(), "120 participants".into()])
        })?;
        assert_eq!(ready.blank_pages, 1);
        let mut cache = Cache::default();
        cache.remember(&ready);
        assert_eq!(cache.reuse(&a), Some(&ready));
        std::fs::write(&file, b"%PDF-1.5\nreplaced\n%%EOF")?;
        assert_eq!(cache.reuse(&a), None);
        std::fs::write(&file, b"%PDF-1.4\n%%EOF")?;
        let unchanged = index_file(&mut db, ready, false, &cancel, |_, _| Err(Failure::Locked))?;
        assert_eq!(unchanged.state, PdfState::Ready);
        let locked = index_file(&mut db, unchanged, true, &cancel, |_, _| {
            Err(Failure::Locked)
        })?;
        assert_eq!(locked.state, PdfState::Protected);
        Ok(())
    }
}

// This short-lived cache avoids hashing thousands of unchanged files on
// consecutive searches. It is not trusted for hits, navigation or saving.
#[derive(Default)]
pub(super) struct Cache(std::collections::HashMap<i64, (Stamp, PdfSource)>);

#[derive(PartialEq, Eq)]
struct Stamp(u64, std::time::SystemTime);

fn stamp(file: &reference_storage::Attachment) -> Option<Stamp> {
    let m = file.path.metadata().ok()?;
    Some(Stamp(m.len(), m.modified().ok()?))
}

impl Cache {
    fn remember(&mut self, source: &PdfSource) {
        if source.state == PdfState::Ready
            && let Some(current) = stamp(&source.attachment)
        {
            self.0
                .insert(source.attachment.id, (current, source.clone()));
        }
    }
    fn reuse(&self, a: &reference_storage::Attachment) -> Option<&PdfSource> {
        let (previous, s) = self.0.get(&a.id)?;
        (s.attachment == *a && stamp(a)? == *previous).then_some(s)
    }
}

fn index_file(
    db: &mut SqliteStore,
    src: PdfSource,
    force: bool,
    stop: &AtomicBool,
    decode: impl FnOnce(&[u8], &AtomicBool) -> Result<Vec<String>, Failure>,
) -> Result<PdfSource, String> {
    if src.sha256.is_none()
        || (!force && !matches!(src.state, PdfState::Pending | PdfState::Processing))
    {
        return Ok(src);
    }
    let id = src.attachment.id;
    let was_ready = src.state == PdfState::Ready;
    if !was_ready {
        db.index_pdf(&src, PdfState::Processing, &[])
            .map_err(|_| t("stale"))?;
    }
    let decoded = db
        .pdf_bytes(&src)
        .map_err(|_| Failure::Damaged)
        .and_then(|b| decode(&b, stop));
    if stop.load(Ordering::Acquire) {
        return Err(t("stopped").into());
    }
    let (status, pages) = match decoded {
        Ok(pages) => (PdfState::Ready, pages),
        Err(Failure::Locked) => (PdfState::Protected, vec![]),
        Err(_) => (PdfState::Failed, vec![]),
    };
    db.index_pdf(&src, status, &pages).map_err(|_| t("stale"))?;
    db.pdf_source(id).map_err(|_| t("db-error").into())
}

pub(super) fn refresh(
    db: &mut SqliteStore,
    ids: &[ReferenceId],
    force: bool,
    stop: &AtomicBool,
    tx: async_channel::Sender<String>,
    cache: &mut Cache,
) -> Result<Vec<PdfSource>, String> {
    let files = db.pdf_attachments(Some(ids)).map_err(|_| t("db-error"))?;
    let n = files.len();
    let mut out = Vec::with_capacity(n);
    for (i, a) in files.into_iter().enumerate() {
        if stop.load(Ordering::Acquire) {
            return Err(t("stopped").into());
        }
        // Progress is disposable when the UI has not rendered the last frame.
        let _ = tx.try_send(format!("{}  {} / {n}   {}", t("indexing"), i + 1, a.name));
        if !force && let Some(prev) = cache.reuse(&a) {
            out.push(prev.clone());
            continue;
        }
        let before = stamp(&a);
        let src = db.pdf_source(a.id).map_err(|_| t("stale"))?;
        if src.attachment.work_id != a.work_id {
            return Err(t("stale").into());
        }
        let ready = index_file(db, src, force, stop, viewer::extract_pages)?;
        if before == stamp(&a) {
            cache.remember(&ready);
        }
        out.push(ready);
    }
    Ok(out)
}
