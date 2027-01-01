//! The caller supplies already intersected, active library IDs. Do not expand
//! the set on an empty result. Offsets are scalar positions in the stored page.
use super::Failure;
use reference_application::pdf::PdfSource;
use reference_domain::{
    Author, Reference, ReferenceId,
    public_link::{bare_doi, numeric_pmid},
};
use reference_storage::SqliteStore;
use std::{
    ops::Range,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Corpus {
    Brief,
    Metadata,
    Pages,
}

pub(super) struct Position {
    pub attachment: i64,
    pub page: usize,
    pub range: Range<usize>,
}

pub(super) struct Item {
    pub work: ReferenceId,
    pub key: String,
    pub text: String,
    pub extra: String,
    pub title: String,
    pub page: Option<Position>,
    pub direct: bool,
}

fn exact(p: &Reference, term: &str) -> bool {
    if term.is_empty() {
        return false;
    }
    let b = &p.bibliography;
    b.doi.as_deref().is_some_and(|d| {
        !bare_doi(d).is_empty() && bare_doi(d).eq_ignore_ascii_case(bare_doi(term))
    }) || b
        .pmid
        .as_deref()
        .and_then(numeric_pmid)
        .is_some_and(|id| numeric_pmid(term).as_ref() == Some(&id))
        || term == p.citation_key.as_str()
        || term == p.citation_key.label()
        || p.citation_key.public_id() == Some(term.trim_start_matches('@'))
}

fn metadata(p: &Reference) -> String {
    let b = &p.bibliography;
    let mut meta = vec![
        p.citation_key.as_str().to_owned(),
        p.citation_key.label().to_owned(),
    ];
    if let Some(year) = b.year {
        meta.push(year.to_string());
    }
    meta.extend(
        [b.doi.clone(), b.pmid.clone(), b.container_title.clone()]
            .into_iter()
            .flatten(),
    );
    meta.extend(b.authors.iter().map(|a| match a {
        Author::Person { family, given } => format!("{family} {given}"),
        Author::Organization(name) => name.clone(),
    }));
    meta.extend(b.metadata.iter().map(|m| m.value.clone()));
    meta.join(" ")
}

// Prefer whitespace near the end of a fragment and overlap adjacent windows.
// A form feed separates detected columns, which must never become one quote.
pub(super) fn fragments(text: &str, width: usize) -> Vec<Range<usize>> {
    let mut result = Vec::new();
    let mut base = 0;
    let width = width.max(1);
    for column in text.split('\u{c}') {
        let chars = column.chars().collect::<Vec<_>>();
        let mut start = 0;
        while start < chars.len() {
            if chars[start].is_whitespace() {
                start += 1;
                continue;
            }
            let mut end = (start + width).min(chars.len());
            if end < chars.len() {
                let lower = start + width * 3 / 4;
                if let Some(p) = (lower..end).rev().find(|&i| chars[i].is_whitespace()) {
                    end = p.max(start + 1);
                }
            }
            result.push(base + start..base + end);
            if end >= chars.len() {
                break;
            }
            start = (end.saturating_sub(width / 8)).max(start + 1);
        }
        base += chars.len() + 1;
    }
    result
}

pub(crate) fn brief(paper: &Reference) -> String {
    let b = &paper.bibliography;
    format!(
        "{} {}",
        b.title,
        b.abstract_text.as_deref().unwrap_or_default()
    )
    .trim()
    .to_owned()
}

// Avoid retaining the raw pages or overlapping fragment text outside one batch.
use reference_storage::vectors::BATCH_LIMIT as BATCH;

pub(super) struct Scan<'a> {
    pub source: Corpus,
    pub refresh: Option<&'a mut super::pdf::Refresh<'a>>,
}

impl From<Corpus> for Scan<'_> {
    fn from(source: Corpus) -> Self {
        Self {
            source,
            refresh: None,
        }
    }
}

pub(super) fn visit<'a>(
    path: &Path,
    input: impl Into<Scan<'a>>,
    ids: &[ReferenceId],
    term: &str,
    stop: &AtomicBool,
    width: usize,
    mut consume: impl FnMut(Vec<Item>) -> Result<(), Failure>,
) -> Result<Vec<PdfSource>, Failure> {
    if stop.load(Ordering::Acquire) {
        return Err(Failure::Stopped);
    }
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let Scan {
        source,
        mut refresh,
    } = input.into();
    if source == Corpus::Pages {
        let db = SqliteStore::reader(path)?;
        let mut batch = Vec::with_capacity(BATCH);
        let mut attachment = None;
        let files = db
            .visit_pdf_pages_with_refresh(
                ids,
                stop,
                |i, n, src| match &mut refresh {
                    Some(callback) => callback(i, n, src),
                    None => Ok(false),
                },
                |page| {
                    // A single attachment update and a whole-project query must form
                    // the same lexical blocks regardless of neighbouring files.
                    if attachment != Some(page.attachment_id) && !batch.is_empty() {
                        consume(std::mem::take(&mut batch))?;
                    }
                    attachment = Some(page.attachment_id);
                    let chars: Vec<_> = page.quote.chars().collect();
                    for range in fragments(&page.quote, width) {
                        if stop.load(Ordering::Acquire) {
                            return Err(Failure::Stopped);
                        }
                        let key = format!(
                            "pdf:{}:{}:{}:{}:{}:{}",
                            reference_storage::PDF_INDEX_REVISION,
                            page.work_id.0,
                            page.attachment_id,
                            page.sha256,
                            page.page,
                            range.start
                        );
                        batch.push(Item {
                            work: page.work_id,
                            title: String::new(),
                            text: chars[range.clone()].iter().collect(),
                            key,
                            extra: String::new(),
                            page: Some(Position {
                                attachment: page.attachment_id,
                                page: page.page,
                                range,
                            }),
                            direct: false,
                        });
                        if batch.len() == BATCH {
                            consume(std::mem::take(&mut batch))?;
                        }
                    }
                    Ok(())
                },
            )?
            .ok_or(Failure::Stopped)?;
        if !batch.is_empty() {
            consume(batch)?;
        }
        return Ok(files);
    }
    for batch in ids.chunks(BATCH) {
        if stop.load(Ordering::Acquire) {
            return Err(Failure::Stopped);
        }
        let mut items = Vec::with_capacity(batch.len());
        for p in SqliteStore::read_selection(path, batch)? {
            items.push(Item {
                work: p.id,
                key: format!("paper:{}", p.id.0),
                direct: exact(&p, term),
                text: brief(&p),
                extra: if source == Corpus::Metadata {
                    metadata(&p)
                } else {
                    String::new()
                },
                title: p.bibliography.title,
                page: None,
            });
        }
        consume(items)?;
    }
    Ok(Vec::new())
}
