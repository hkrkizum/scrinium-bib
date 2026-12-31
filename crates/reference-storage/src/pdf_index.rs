//! One atomic, replaceable text projection per attachment and extractor version.
mod text;

use crate::{
    Attachment, Result, SqliteStore, StorageError, attachments, migration::check_schema, writers,
};
use reference_domain::ReferenceId;
use rusqlite::{Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    ops::Range,
    sync::atomic::{AtomicBool, Ordering},
};

// Keep the input limit aligned with the PDF renderer, including when a
// linked file grows after opening its handle.
const MAX_FILE: u64 = 256 * 1024 * 1024;

fn checked_file(attachment: &Attachment) -> Result<std::fs::File> {
    if attachment.missing {
        return Err(StorageError::Attachment);
    }
    let file = std::fs::File::open(&attachment.path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > MAX_FILE {
        return Err(StorageError::Attachment);
    }
    Ok(file)
}

pub(super) fn fingerprint(attachment: &Attachment) -> Result<String> {
    let mut file = checked_file(attachment)?.take(MAX_FILE + 1);
    let mut header = [0; 5];
    file.read_exact(&mut header)?;
    if &header != b"%PDF-" {
        return Err(StorageError::Attachment);
    }
    let mut sha = Sha256::new();
    sha.update(header);
    let mut buf = [0; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        sha.update(&buf[..n]);
    }
    if file.limit() == 0 {
        return Err(StorageError::Attachment);
    }
    Ok(sha.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Bump on changes to glyph ordering, page extraction or text normalization.
pub const REVISION: i64 = 1;

/// Coverage for the bytes found at the current attachment location.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PdfState {
    /// New or replaced document.
    Pending,
    /// Extraction started but has not completed. Safe to retry.
    Processing,
    /// At least one searchable page.
    Ready,
    /// A password is required.
    Protected,
    /// Extraction succeeded without searchable characters.
    NoText,
    /// No accessible local file.
    Missing,
    /// Extraction or validation failed.
    Failed,
}

impl PdfState {
    fn code(self) -> Result<&'static str> {
        match self {
            Self::Processing => Ok("processing"),
            Self::Ready => Ok("ready"),
            Self::Protected => Ok("protected"),
            Self::NoText => Ok("blank"),
            Self::Failed => Ok("failed"),
            _ => Err(StorageError::Attachment),
        }
    }
}

/// Observed version for scheduling differential background extraction.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfSource {
    /// Parent work title.
    pub title: String,
    /// Current attachment association.
    pub attachment: Attachment,
    /// Current bytes, independent of the digest recorded at attachment time.
    pub sha256: Option<String>,
    /// Coverage of this version.
    pub state: PdfState,
    /// Number of physical pages in this extraction.
    pub pages: usize,
    /// Pages with no text in this extraction.
    pub blank_pages: usize,
}

/// One exact occurrence mapped back to the original PDF text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PdfHit {
    /// Owning work.
    pub work_id: ReferenceId,
    /// Parent work title.
    pub title: String,
    /// Stable attachment ID.
    pub attachment_id: i64,
    /// Displayed filename.
    pub name: String,
    /// Indexed document revision.
    pub sha256: String,
    /// One-based physical page.
    pub page: usize,
    /// Half-open Unicode scalar positions in the raw page.
    pub range: Range<usize>,
    /// Context surrounding the match.
    pub excerpt: String,
    /// Exact text of the match before normalization.
    pub quote: String,
}

/// A literal search and the coverage verified for that search.
#[derive(Debug, Default)]
pub struct PdfMatches {
    /// Current state of every file in the requested scope.
    pub files: Vec<PdfSource>,
    /// Only matches from the exact ready versions listed above.
    pub hits: Vec<PdfHit>,
}

fn scope_set(scope: Option<&[ReferenceId]>) -> Option<HashSet<ReferenceId>> {
    scope.map(|ids| ids.iter().copied().collect())
}

fn verified(db: &Connection, attachment: Attachment) -> Result<PdfSource> {
    let id = attachment.id;
    let title = db.query_row(
        "SELECT title FROM works WHERE id=?1",
        [attachment.work_id.0],
        |r| r.get(0),
    )?;
    let mut source = PdfSource {
        title,
        attachment,
        sha256: None,
        state: PdfState::Missing,
        pages: 0,
        blank_pages: 0,
    };
    if source.attachment.missing {
        return Ok(source);
    }
    let Ok(digest) = fingerprint(&source.attachment) else {
        source.state = PdfState::Failed;
        return Ok(source);
    };
    let coverage = db
        .prepare_cached(
            "SELECT state,pages,blank_pages FROM pdf_index
        WHERE attachment_id=?1 AND digest=?2 AND revision=?3",
        )?
        .query_row((id, &digest, REVISION), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, u32>(1)? as usize,
                row.get::<_, u32>(2)? as usize,
            ))
        })
        .optional()?;
    source.sha256 = Some(digest);
    source.state = PdfState::Pending;
    if let Some((state, pages, blank_pages)) = coverage {
        source.pages = pages;
        source.blank_pages = blank_pages;
        source.state = match state.as_str() {
            "processing" => PdfState::Processing,
            "ready" => PdfState::Ready,
            "blank" => PdfState::NoText,
            "protected" => PdfState::Protected,
            "failed" => PdfState::Failed,
            _ => return Err(StorageError::InvalidField("PDF coverage")),
        };
    }
    Ok(source)
}

fn current(db: &Connection, source: &PdfSource) -> Result<()> {
    attachments::require_active(db, source.attachment.work_id)?;
    if source.attachment.missing
        || attachments::load(db, source.attachment.id)? != source.attachment
    {
        return Err(StorageError::Attachment);
    }
    Ok(())
}

impl SqliteStore {
    /// Enumerate active files without reading file contents. An empty scope selects no works.
    pub fn pdf_attachments(&self, scope: Option<&[ReferenceId]>) -> Result<Vec<Attachment>> {
        let selected = scope_set(scope);
        let digest = attachments::missing::digest_column(&self.db)?;
        let mut sql=self.db.prepare(&format!("SELECT work_id,name,role,mode,path,{digest},id,origin
            FROM attachments a WHERE NOT EXISTS(SELECT 1 FROM trash t WHERE t.work_id=a.work_id) ORDER BY id"))?;
        let mut rows = sql.query([])?;
        let mut files = Vec::new();
        while let Some(row) = rows.next()? {
            let work = ReferenceId(row.get(0)?);
            if selected.as_ref().is_none_or(|s| s.contains(&work)) {
                files.push(attachments::read_attachment(&self.db, row.get(6)?, row)?);
            }
        }
        Ok(files)
    }

    /// Recheck the current bytes of one active PDF.
    pub fn pdf_source(&self, attachment_id: i64) -> Result<PdfSource> {
        let file = attachments::load(&self.db, attachment_id)?;
        attachments::require_active(&self.db, file.work_id)?;
        verified(&self.db, file)
    }

    /// Recompute coverage even when external edits preserve size and timestamps.
    pub fn pdf_sources(&self, scope: Option<&[ReferenceId]>) -> Result<Vec<PdfSource>> {
        self.pdf_attachments(scope)?
            .into_iter()
            .map(|file| verified(&self.db, file))
            .collect()
    }

    /// Read the exact revision reviewed by the user or background worker.
    pub fn pdf_bytes(&self, source: &PdfSource) -> Result<Vec<u8>> {
        current(&self.db, source)?;
        let digest = source.sha256.as_ref().ok_or(StorageError::Attachment)?;
        let file = checked_file(&source.attachment)?;
        let mut bytes = Vec::with_capacity(file.metadata()?.len().min(MAX_FILE) as usize);
        file.take(MAX_FILE + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > MAX_FILE {
            return Err(StorageError::Attachment);
        }
        if Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            != *digest
        {
            return Err(StorageError::AttachmentHashMismatch);
        }
        Ok(bytes)
    }

    /// Publish one physical page per string, including blank pages. Pass no
    /// pages to mark work in progress or record a failed extraction.
    pub fn index_pdf(
        &mut self,
        source: &PdfSource,
        mut state: PdfState,
        pages: &[String],
    ) -> Result<()> {
        if !pages.is_empty() && !matches!(state, PdfState::Ready | PdfState::NoText) {
            return Err(StorageError::Attachment);
        }
        let projected: Vec<_> = pages.iter().map(|p| text::projection(p)).collect();
        let blank = projected.iter().filter(|s| s.is_empty()).count();
        if matches!(state, PdfState::Ready | PdfState::NoText) {
            state = if blank == pages.len() {
                PdfState::NoText
            } else {
                PdfState::Ready
            };
        }
        let code = state.code()?;
        let id = source.attachment.id;
        current(&self.db, source)?;
        let digest = fingerprint(&source.attachment)?;
        if Some(&digest) != source.sha256.as_ref() {
            return Err(StorageError::AttachmentHashMismatch);
        }
        let tx = writers::foreground(&mut self.db)?;
        check_schema(&tx, false)?;
        current(&tx, source)?;
        tx.execute("DELETE FROM pdf_index WHERE attachment_id=?1", [id])?;
        tx.execute(
            "INSERT INTO pdf_index VALUES (?1,?2,?3,?4,?5,?6)",
            (id, digest, REVISION, code, pages.len() as i64, blank as i64),
        )?;
        {
            let mut sql = tx.prepare(
                "INSERT INTO pdf_pages(attachment_id,page,raw,folded) VALUES (?1,?2,?3,?4)",
            )?;
            for (idx, (raw, folded)) in pages.iter().zip(projected).enumerate() {
                if !folded.is_empty() {
                    sql.execute((id, idx as i64 + 1, raw, folded))?;
                }
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Deliver one page at a time, without keeping a read transaction open
    /// during the callback. Only a complete scan returns verified coverage.
    pub fn visit_pdf_pages<E: From<StorageError>>(
        &self,
        ids: &[ReferenceId],
        stop: &AtomicBool,
        mut visit: impl FnMut(PdfHit) -> std::result::Result<(), E>,
    ) -> std::result::Result<Option<Vec<PdfSource>>, E> {
        if stop.load(Ordering::Acquire) {
            return Ok(None);
        }
        let mut files = Vec::new();
        if ids.is_empty() {
            return Ok(Some(files));
        }
        for file in self.pdf_attachments(Some(ids))? {
            if stop.load(Ordering::Acquire) {
                return Ok(None);
            }
            let source = verified(&self.db, file)?;
            if source.state == PdfState::Ready {
                let mut after = 0;
                let expected = source
                    .pages
                    .checked_sub(source.blank_pages)
                    .ok_or(StorageError::Attachment)?;
                for _ in 0..expected {
                    if stop.load(Ordering::Acquire) {
                        return Ok(None);
                    }
                    let page = self.indexed_page_after(&source, after)?;
                    after = page.page;
                    visit(page)?;
                }
            }
            files.push(source);
        }
        Ok((!stop.load(Ordering::Acquire)).then_some(files))
    }

    fn indexed_page_after(&self, source: &PdfSource, after: usize) -> Result<PdfHit> {
        let file = &source.attachment;
        let digest = source.sha256.as_ref().ok_or(StorageError::Attachment)?;
        let mut pages = self.db.prepare_cached(
            "SELECT p.page,p.raw FROM pdf_pages p
             JOIN pdf_index i ON i.attachment_id=p.attachment_id
             JOIN attachments a ON a.id=p.attachment_id
             WHERE p.attachment_id=?1 AND i.revision=?2 AND i.digest=?3 AND i.state='ready'
               AND a.work_id=?4 AND NOT EXISTS (SELECT 1 FROM trash t WHERE t.work_id=a.work_id)
               AND p.page>?5 ORDER BY p.page LIMIT 1",
        )?;
        let (page, quote): (u32, String) = pages.query_row(
            (file.id, REVISION, digest, file.work_id.0, after as i64),
            |r| Ok((r.get(0)?, r.get(1)?)),
        )?;
        Ok(PdfHit {
            work_id: file.work_id,
            title: source.title.clone(),
            attachment_id: file.id,
            name: file.name.clone(),
            sha256: digest.clone(),
            page: page as usize,
            range: 0..quote.chars().count(),
            excerpt: quote.chars().take(160).collect(),
            quote,
        })
    }

    /// Recover a winning fragment after ranking, provided its file revision
    /// and one-based page still exist. Ranges are Unicode scalar offsets.
    pub fn pdf_fragment(
        &self,
        source: &PdfSource,
        page: usize,
        range: Range<usize>,
    ) -> Result<PdfHit> {
        if source.state != PdfState::Ready
            || range.is_empty()
            || self.pdf_source(source.attachment.id)? != *source
        {
            return Err(StorageError::Attachment);
        }
        let after = page.checked_sub(1).ok_or(StorageError::Attachment)?;
        let mut hit = self.indexed_page_after(source, after)?;
        if hit.page != page || range.end > hit.range.end {
            return Err(StorageError::Attachment);
        }
        hit.quote = hit
            .quote
            .chars()
            .skip(range.start)
            .take(range.len())
            .collect();
        hit.excerpt = hit.quote.chars().take(180).collect();
        hit.range = range;
        Ok(hit)
    }

    /// Collect a small selection. Large callers should use `visit_pdf_pages`.
    pub fn semantic_pages(&self, ids: &[ReferenceId]) -> Result<Vec<PdfHit>> {
        let mut hits = Vec::new();
        self.visit_pdf_pages(ids, &AtomicBool::new(false), |page| {
            hits.push(page);
            Ok::<_, StorageError>(())
        })?;
        Ok(hits)
    }

    /// Look up literal phrases in active, current attachments. A trigram
    /// posting list narrows candidates except for one- and two-scalar terms.
    pub fn search_pdf(
        &self,
        query: &str,
        scope: Option<&[ReferenceId]>,
        limit: usize,
    ) -> Result<Vec<PdfHit>> {
        self.literal_hits(query, scope, limit, None, &AtomicBool::new(false))
    }

    /// Verify attachments for both the result list and its coverage log.
    /// Cancellation discards the partial results together with the counts.
    pub fn search_pdf_with_coverage(
        &self,
        query: &str,
        ids: &[ReferenceId],
        limit: usize,
        stop: &AtomicBool,
    ) -> Result<Option<PdfMatches>> {
        let mut files = Vec::new();
        if !ids.is_empty() && !stop.load(Ordering::Acquire) {
            for file in self.pdf_attachments(Some(ids))? {
                if stop.load(Ordering::Acquire) {
                    return Ok(None);
                }
                files.push(verified(&self.db, file)?);
            }
        }
        if stop.load(Ordering::Acquire) {
            return Ok(None);
        }
        let ready = files
            .iter()
            .filter(|file| file.state == PdfState::Ready)
            .map(|file| (file.attachment.id, file))
            .collect();
        let hits = self.literal_hits(query, Some(ids), limit, Some(ready), stop)?;
        Ok((!stop.load(Ordering::Acquire)).then_some(PdfMatches { files, hits }))
    }

    fn literal_hits(
        &self,
        query: &str,
        scope: Option<&[ReferenceId]>,
        limit: usize,
        ready: Option<HashMap<i64, &PdfSource>>,
        stop: &AtomicBool,
    ) -> Result<Vec<PdfHit>> {
        let term = text::query(query);
        if limit == 0 || term.is_empty() || term.contains(['\u{c}', '\0']) || scope == Some(&[]) {
            return Ok(Vec::new());
        }
        let selected = scope_set(scope);
        let (condition, value) = if term.chars().count() >= 3 {
            (
                "p.id IN (SELECT rowid FROM pdf_fts WHERE pdf_fts MATCH ?1)",
                format!("\"{}\"", term.replace('"', "\"\"")),
            )
        } else {
            ("instr(p.folded,?1)>0", term.clone())
        };
        let mut sql = self.db.prepare(&format!(
            "SELECT p.attachment_id,a.work_id,i.digest,p.page,p.raw FROM pdf_pages p
            JOIN pdf_index i ON i.attachment_id=p.attachment_id
            JOIN attachments a ON a.id=p.attachment_id
            WHERE {condition} AND i.revision=?2 AND i.state='ready'
              AND NOT EXISTS (SELECT 1 FROM trash t WHERE t.work_id=a.work_id)
            ORDER BY p.attachment_id,p.page"
        ))?;
        let mut rows = sql.query((value, REVISION))?;
        let mut hits = Vec::new();
        let mut current: Option<PdfSource> = None;
        while let Some(row) = rows.next()? {
            if stop.load(Ordering::Acquire) {
                break;
            }
            let work = ReferenceId(row.get(1)?);
            if selected.as_ref().is_some_and(|s| !s.contains(&work)) {
                continue;
            }
            let id = row.get(0)?;
            let source = if let Some(ready) = &ready {
                let Some(&source) = ready.get(&id) else {
                    continue;
                };
                source
            } else {
                if current.as_ref().is_none_or(|src| src.attachment.id != id) {
                    current = Some(self.pdf_source(id)?);
                }
                current.as_ref().ok_or(StorageError::Attachment)?
            };
            let digest: String = row.get(2)?;
            if source.attachment.work_id != work || source.sha256.as_ref() != Some(&digest) {
                continue;
            }
            let raw: String = row.get(4)?;
            let chars: Vec<_> = raw.chars().collect();
            for range in text::matches(&raw, &term) {
                let excerpt = chars
                    [range.start.saturating_sub(55)..(range.end + 55).min(chars.len())]
                    .iter()
                    .collect();
                hits.push(PdfHit {
                    work_id: work,
                    title: source.title.clone(),
                    attachment_id: id,
                    name: source.attachment.name.clone(),
                    sha256: digest.clone(),
                    page: row.get::<_, u32>(3)? as usize,
                    quote: chars[range.clone()].iter().collect(),
                    range,
                    excerpt,
                });
                if hits.len() == limit {
                    return Ok(hits);
                }
            }
        }
        Ok(hits)
    }
}
