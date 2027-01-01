//! Bounded lexical cache shared by interactive retrieval and background preparation.
use super::{
    corpus::{self, Corpus, Item},
    error::Failure,
    index,
};
use reference_application::pdf::PdfSource;
use reference_domain::{ReferenceId, discovery::Ranker};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

// Keep the cache unit aligned with corpus::visit. Never trust a partial block.
pub(super) fn unpack(mut bytes: &[u8], count: usize) -> Option<Vec<&[u8]>> {
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let (n, rest) = bytes.split_first_chunk::<4>()?;
        let (row, tail) = rest.split_at_checked(u32::from_le_bytes(*n) as usize)?;
        rows.push(row);
        bytes = tail;
    }
    bytes.is_empty().then_some(rows)
}

pub(super) const DEFAULT_WIDTH: usize = 504;

pub(super) struct Blocks {
    cache: Option<reference_storage::terms::TermCache>,
    pending: Vec<([u8; 32], Vec<u8>)>,
    buffered: usize,
}

impl Blocks {
    pub(super) fn new(cache: Option<reference_storage::terms::TermCache>) -> Self {
        Self {
            cache,
            pending: Vec::new(),
            buffered: 0,
        }
    }
    pub(super) fn flush(&mut self) -> Result<(), Failure> {
        if let Some(store) = &mut self.cache {
            store.save(&self.pending)?;
        }
        self.pending.clear();
        self.buffered = 0;
        Ok(())
    }
    pub(super) fn visit(
        &mut self,
        items: Vec<Item>,
        singles: bool,
        stop: &AtomicBool,
        mut consume: impl FnMut(Item, Option<&[u8]>),
    ) -> Result<bool, Failure> {
        let block = self
            .cache
            .as_ref()
            .filter(|_| items.iter().map(|item| item.text.len()).sum::<usize>() <= 1024 * 1024)
            .map(|store| {
                let key = store.block(items.iter().map(|item| item.text.as_str()), singles);
                (key, store.fetch(&key).ok().flatten())
            });
        let rows = block
            .as_ref()
            .and_then(|(_, data)| unpack(data.as_deref()?, items.len()));
        let mut output = Vec::new();
        for (i, item) in items.into_iter().enumerate() {
            if stop.load(Ordering::Acquire) {
                return Err(Failure::Stopped);
            }
            if let Some(rows) = rows.as_ref() {
                consume(item, Some(rows[i]));
            } else if block.is_some() {
                let data = Ranker::frequencies(&item.text, singles);
                output.extend_from_slice(&(data.len() as u32).to_le_bytes());
                output.extend_from_slice(&data);
                consume(item, Some(&data));
            } else {
                consume(item, None);
            }
        }
        if let Some((key, _)) = block
            && !output.is_empty()
        {
            self.buffered += output.len();
            self.pending.push((key, output));
        }

        // Bound transactions outside inference. Interactive searches can continue
        // without the cache. Explicit preparation must report failed writes.
        if self.buffered >= 1024 * 1024 && self.flush().is_err() {
            *self = Self::new(None);
        }
        Ok(rows.is_some())
    }
}

pub(crate) struct Prepared {
    pub files: Vec<PdfSource>,
    pub total: usize,
    pub reused: usize,
}

/// Compute ordinary BM25 counts without running a query, loading a model or
/// retaining page text. Single-character CJK counts remain demand driven.
pub(crate) fn precompute_pages(
    path: &Path,
    ids: &[ReferenceId],
    stop: &AtomicBool,
    mut progress: impl FnMut(usize),
) -> Result<Prepared, Failure> {
    if stop.load(Ordering::Acquire) {
        return Err(Failure::Stopped);
    }
    let mut blocks = Blocks::new(Some(reference_storage::terms::TermCache::open(path)?));
    let mut total = 0;
    let mut reused = 0;
    let mut files = Vec::new();
    let custom = index::active(path)
        .ok()
        .flatten()
        .as_ref()
        .map(index::width)
        .filter(|w| *w != DEFAULT_WIDTH);
    for width in std::iter::once(DEFAULT_WIDTH).chain(custom) {
        files = corpus::visit(path, Corpus::Pages, ids, "", stop, width, |items| {
            total += items.len();
            let count = items.len();
            if blocks.visit(items, false, stop, |_, _| {})? {
                reused += count;
            }
            if blocks.cache.is_none() {
                return Err(Failure::Database);
            }
            progress(total);
            Ok(())
        })?;
        if stop.load(Ordering::Acquire) {
            return Err(Failure::Stopped);
        }
        blocks.flush()?;
    }
    Ok(Prepared {
        files,
        total,
        reused,
    })
}
