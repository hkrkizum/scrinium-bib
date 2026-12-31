//! The caller supplies already intersected, active library IDs. Do not expand
//! the set on an empty result. Offsets are scalar positions in the stored page.
use reference_domain::{
    Author, Reference, ReferenceId,
    public_link::{bare_doi, numeric_pmid},
};
use reference_storage::{PdfHit, SqliteStore};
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

pub(super) struct Item {
    pub work: ReferenceId,
    pub key: String,
    pub text: String,
    pub extra: String,
    pub title: String,
    pub page: Option<PdfHit>,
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

pub(super) fn collect(
    path: &Path,
    source: Corpus,
    ids: &[ReferenceId],
    term: &str,
    stop: &AtomicBool,
    width: usize,
) -> Result<Vec<Item>, String> {
    let mut items = Vec::new();
    if ids.is_empty() {
        return Ok(items);
    }
    if source == Corpus::Pages {
        let db = SqliteStore::open_existing(path).map_err(|e| e.to_string())?;
        for mut page in db.semantic_pages(ids).map_err(|e| e.to_string())? {
            if stop.load(Ordering::Acquire) {
                return Err("Stopped".into());
            }
            let full = std::mem::take(&mut page.quote);
            let chars: Vec<_> = full.chars().collect();
            for range in fragments(&full, width) {
                let text = chars[range.clone()].iter().collect::<String>();
                let mut hit = page.clone();
                hit.range = range;
                hit.excerpt = text.chars().take(180).collect();
                let key = format!(
                    "pdf:{}:{}:{}:{}:{}:{}",
                    reference_storage::PDF_INDEX_REVISION,
                    hit.work_id.0,
                    hit.attachment_id,
                    hit.sha256,
                    hit.page,
                    hit.range.start
                );
                items.push(Item {
                    work: hit.work_id,
                    title: hit.title.clone(),
                    text,
                    key,
                    extra: String::new(),
                    page: Some(hit),
                    direct: false,
                });
            }
        }
    } else {
        for batch in ids.chunks(128) {
            if stop.load(Ordering::Acquire) {
                return Err("Stopped".into());
            }
            for p in SqliteStore::read_selection(path, batch).map_err(|e| e.to_string())? {
                let b = &p.bibliography;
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
                    title: b.title.clone(),
                    page: None,
                });
            }
        }
    }
    Ok(items)
}
