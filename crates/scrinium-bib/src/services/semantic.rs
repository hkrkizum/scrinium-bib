//! Offline inference, scoped retrieval and resumable library indexes.
pub(crate) mod atlas;
mod candle;
mod corpus;
mod engine;
mod index;
pub(crate) mod jobs;
pub(crate) mod literal;
mod model;
pub(crate) mod native;
mod overview;
pub(crate) mod pdf;
mod pool;
mod rten;
#[cfg(test)]
mod tests;

use self::{corpus::Item, engine::Encoder, index::Session};
pub(crate) use self::{
    corpus::{Corpus, brief},
    index::{
        Change, Cleanup, Probe, Settings, active, change, generation, inspect, install, prepare,
    },
    model::Model,
    overview::settings,
};
pub(crate) use reference_application::pdf::{PDF_INDEX_REVISION, PdfHit, PdfSource, PdfState};
use reference_domain::{
    ReferenceId,
    discovery::{Centroid, Method, Ranker, unit_cosine},
};
use reference_storage::{SqliteStore, StorageError};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

type NativeResult<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

#[derive(Debug)]
pub(crate) enum Failure {
    NoModel,
    Model(String),
    Database,
    Stopped,
    Stale,
    Trash,
    Empty,
    Protected,
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Failure {}

impl From<StorageError> for Failure {
    fn from(_: StorageError) -> Self {
        Self::Database
    }
}

impl From<String> for Failure {
    fn from(error: String) -> Self {
        Self::Model(error)
    }
}

pub(crate) struct Plan {
    pub method: Method,
    pub term: String,
    pub source: Corpus,
    pub seeds: Vec<ReferenceId>,
}

pub(crate) struct Found {
    pub work: ReferenceId,
    pub title: String,
    pub text: String,
    pub direct: bool,
    pub lexical: Option<Evidence>,
    pub semantic: Option<Evidence>,
}

pub(crate) struct Evidence {
    pub page: Option<PdfHit>,
    pub score: f64,
    pub terms: Vec<String>,
}

pub(crate) struct Output {
    pub rows: Vec<Found>,
    pub model: Option<String>,
    pub fallback: Option<Failure>,
    pub files: Vec<PdfSource>,
    pub total: usize,
    pub reused: usize,
}

fn optional_model<T>(
    result: Result<T, String>,
    method: Method,
    stop: &AtomicBool,
    fallback: &mut Option<Failure>,
) -> Result<Option<T>, Failure> {
    if stop.load(Ordering::Acquire) {
        return Err(Failure::Stopped);
    }
    match result {
        Ok(value) => Ok(Some(value)),
        Err(error) if method == Method::Hybrid => {
            *fallback = Some(Failure::Model(error));
            Ok(None)
        }
        Err(error) => Err(Failure::Model(error)),
    }
}

struct Dense<'a, E> {
    session: Session<'a, E>,
    query: Vec<f32>,
    scores: Vec<Option<f64>>,
    reused: usize,
}

impl<'a, E: Encoder> Dense<'a, E> {
    fn new(
        path: &'a Path,
        model: &'a Model,
        plan: &Plan,
        stop: &'a AtomicBool,
        acquire: &'a index::Factory<'a, E>,
    ) -> Result<Self, String> {
        let mut session = Session::with_factory(path, model, stop, acquire)?;
        let query = if plan.seeds.is_empty() {
            session
                .encode(&[format!("{}{}", model.query_prefix, plan.term.trim())])?
                .pop()
                .ok_or("Empty query")?
        } else {
            Vec::new()
        };
        Ok(Self {
            session,
            query,
            scores: Vec::new(),
            reused: 0,
        })
    }

    fn compare(
        &mut self,
        items: &[Item],
        recommend: bool,
        mut progress: impl FnMut(usize),
    ) -> Result<(), String> {
        let offset = self.scores.len();
        self.scores.resize(offset + items.len(), None);
        let stats = self.session.scan(
            items,
            recommend,
            |n, _| progress(offset + n),
            |i, v| {
                self.scores[offset + i] = unit_cosine(v, &self.query);
            },
        )?;
        self.reused += stats.reused;
        Ok(())
    }

    fn label(&self, path: &Path) -> Result<String, String> {
        let model = self.session.profile;
        let current = model.generation()?;
        if generation(path)?.as_ref() != Some(&current) {
            return Err("Model selection changed. Search again.".into());
        }
        Ok(format!("{} / {}", model.label(), current))
    }
}

// Store offsets, never all extracted fragments. Read text for the winners only.
struct Summary {
    work: ReferenceId,
    title: String,
    text: String,
    direct: bool,
}

struct Candidates {
    ranker: Ranker,
    papers: Vec<Summary>,
    positions: Vec<corpus::Position>,
}

// Keep the cache unit aligned with corpus::visit. Never trust a partial block.
fn unpack(mut bytes: &[u8], count: usize) -> Option<Vec<&[u8]>> {
    let mut rows = Vec::with_capacity(count);
    for _ in 0..count {
        let (n, rest) = bytes.split_first_chunk::<4>()?;
        let (row, tail) = rest.split_at_checked(u32::from_le_bytes(*n) as usize)?;
        rows.push(row);
        bytes = tail;
    }
    bytes.is_empty().then_some(rows)
}

impl Candidates {
    fn push(&mut self, item: Item, data: Option<&[u8]>) {
        if !data.is_some_and(|bytes| self.ranker.push_index(item.work.0, bytes, item.direct)) {
            self.ranker.push(item.work.0, &item.text, item.direct);
        }
        if let Some(page) = item.page {
            self.positions.push(page);
        } else {
            self.papers.push(Summary {
                work: item.work,
                title: item.title,
                text: item.text.chars().take(180).collect(),
                direct: item.direct,
            });
        }
    }

    fn finish(
        self,
        path: &Path,
        files: &[PdfSource],
        scores: &[Option<f64>],
        stop: &AtomicBool,
    ) -> Result<Vec<Found>, Failure> {
        let db = (!self.positions.is_empty())
            .then(|| SqliteStore::reader(path))
            .transpose()?;
        let sources: std::collections::HashMap<_, _> = files
            .iter()
            .map(|file| (file.attachment.id, file))
            .collect();
        let page = |index: usize| -> Result<Option<PdfHit>, Failure> {
            let Some(db) = &db else {
                return Ok(None);
            };
            let p = self.positions.get(index).ok_or(Failure::Stale)?;
            let file = sources.get(&p.attachment).ok_or(Failure::Stale)?;
            db.pdf_fragment_while(file, p.page, p.range.clone(), stop)
                .map(Some)
                .map_err(|_| pdf::interrupted(stop))
        };
        let mut rows = Vec::new();
        for r in self.ranker.finish(scores, 1001) {
            if stop.load(Ordering::Acquire) {
                return Err(Failure::Stopped);
            }
            let lexical = if let (Some(index), Some(score)) = (r.lexical_index, r.lexical) {
                Some(Evidence {
                    score,
                    terms: r.terms,
                    page: page(index)?,
                })
            } else {
                None
            };
            let semantic = if let (Some(index), Some(score)) = (r.semantic_index, r.similarity) {
                let hit = if r.lexical_index == Some(index) {
                    lexical.as_ref().and_then(|l| l.page.clone())
                } else {
                    page(index)?
                };
                Some(Evidence {
                    score,
                    terms: Vec::new(),
                    page: hit,
                })
            } else {
                None
            };
            let (work, title, text, direct) = if let Some(p) = self.papers.get(r.index) {
                (p.work, p.title.clone(), p.text.clone(), p.direct)
            } else {
                let hit = lexical
                    .as_ref()
                    .and_then(|l| l.page.as_ref())
                    .or_else(|| semantic.as_ref()?.page.as_ref())
                    .ok_or(Failure::Stale)?;
                (hit.work_id, hit.title.clone(), String::new(), false)
            };
            rows.push(Found {
                work,
                title,
                text,
                direct,
                lexical,
                semantic,
            });
        }
        Ok(rows)
    }
}

const DEFAULT_WIDTH: usize = 504;

struct Blocks {
    cache: Option<reference_storage::terms::TermCache>,
    pending: Vec<([u8; 32], Vec<u8>)>,
    buffered: usize,
}

impl Blocks {
    fn new(cache: Option<reference_storage::terms::TermCache>) -> Self {
        Self {
            cache,
            pending: Vec::new(),
            buffered: 0,
        }
    }
    fn flush(&mut self) -> Result<(), Failure> {
        if let Some(store) = &mut self.cache {
            store.save(&self.pending)?;
        }
        self.pending.clear();
        self.buffered = 0;
        Ok(())
    }
    fn visit(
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
    let custom = active(path)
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

// Speculation uses the same exclusive lease and expiry as interactive queries.
// Never start a second worker, select a profile or materialize a vector index.
pub(crate) fn prewarm(
    path: &Path,
    method: Option<Method>,
    stop: &AtomicBool,
) -> Result<bool, Failure> {
    if !matches!(method, Some(Method::Semantic | Method::Hybrid)) || stop.load(Ordering::Acquire) {
        return Ok(false);
    }
    let Some(model) = active(path)? else {
        return Ok(false);
    };
    let worker = pool::Lease::acquire(path, &model, stop)?;
    if stop.load(Ordering::Acquire) || active(path)?.as_ref() != Some(&model) {
        return Ok(false);
    }
    worker.park();
    Ok(true)
}

pub(crate) fn run<'a>(
    path: &Path,
    plan: &Plan,
    ids: &[ReferenceId],
    stop: &AtomicBool,
    progress: impl FnMut(usize, Option<usize>),
    refresh: Option<&'a mut pdf::Refresh<'a>>,
) -> Result<Output, Failure> {
    run_with(
        path,
        plan,
        ids,
        stop,
        progress,
        &pool::Lease::acquire,
        refresh,
    )
}

fn run_with<'a, E: Encoder>(
    path: &Path,
    plan: &Plan,
    ids: &[ReferenceId],
    stop: &AtomicBool,
    mut progress: impl FnMut(usize, Option<usize>),
    acquire: &index::Factory<'_, E>,
    refresh: Option<&'a mut pdf::Refresh<'a>>,
) -> Result<Output, Failure> {
    if stop.load(Ordering::Acquire) {
        return Err(Failure::Stopped);
    }
    let recommend = !plan.seeds.is_empty();
    if !recommend && plan.term.trim().is_empty() {
        return Err(Failure::Empty);
    }
    let omit: std::collections::HashSet<_> = plan.seeds.iter().copied().collect();
    let ids: Vec<_> = ids
        .iter()
        .copied()
        .filter(|id| !omit.contains(id))
        .collect();
    let mut fallback = None;
    let model = if plan.method == Method::Keywords {
        None
    } else {
        match active(path)
            .map_err(Failure::Model)
            .and_then(|m| m.ok_or(Failure::NoModel))
        {
            Ok(model) => Some(model),
            Err(error) if plan.method == Method::Hybrid => {
                fallback = Some(error);
                None
            }
            Err(error) => return Err(error),
        }
    };
    let width = model.as_ref().map_or(DEFAULT_WIDTH, index::width);
    let mut dense = match &model {
        Some(m) => optional_model(
            Dense::new(path, m, plan, stop, acquire),
            plan.method,
            stop,
            &mut fallback,
        )?,
        None => None,
    };
    // Stream votes in the same bounded windows as ordinary corpus reads. Only
    // the lexical query needs the complete concatenated text.
    let mut term = String::new();
    if recommend {
        let mut center = Centroid::new(model.as_ref().map_or(0, |m| m.dimension));
        corpus::visit(path, Corpus::Brief, &plan.seeds, "", stop, 0, |batch| {
            if plan.method != Method::Semantic {
                for item in &batch {
                    if !term.is_empty() {
                        term.push(' ');
                    }
                    term.push_str(&item.text);
                }
            }
            if let Some(engine) = dense.as_mut() {
                let votes = engine
                    .session
                    .scan(&batch, true, |_, _| {}, |_, v| center.add(v));
                if optional_model(votes, plan.method, stop, &mut fallback)?.is_none() {
                    dense = None;
                }
            }
            Ok(())
        })?;
        if let Some(engine) = dense.as_mut() {
            let query = center
                .finish()
                .ok_or_else(|| "Invalid seed embeddings".to_owned());
            if let Some(vector) = optional_model(query, plan.method, stop, &mut fallback)? {
                engine.query = vector;
            } else {
                dense = None;
            }
        }
    } else {
        term.push_str(plan.term.trim());
    }
    let mut candidates = Candidates {
        ranker: Ranker::new(plan.method, &term),
        papers: Vec::new(),
        positions: Vec::new(),
    };
    let total = (plan.source != Corpus::Pages).then_some(ids.len());
    let mut blocks = Blocks::new(
        (plan.method != Method::Semantic)
            .then(|| reference_storage::terms::TermCache::open(path).ok())
            .flatten(),
    );
    let files = corpus::visit(
        path,
        corpus::Scan {
            source: plan.source,
            refresh,
        },
        &ids,
        &term,
        stop,
        width,
        |mut items| {
            if let Some(engine) = &mut dense {
                let result = engine.compare(&items, recommend, |n| progress(n, total));
                if optional_model(result, plan.method, stop, &mut fallback)?.is_none() {
                    dense = None;
                }
            }
            for item in &mut items {
                if !item.extra.is_empty() {
                    item.text.push(' ');
                    item.text.push_str(&item.extra);
                }
            }
            let singles = candidates.ranker.singles();
            blocks.visit(items, singles, stop, |item, data| {
                candidates.push(item, data)
            })?;
            Ok(())
        },
    )?;
    if stop.load(Ordering::Acquire) {
        return Err(Failure::Stopped);
    }
    // A full or unavailable cache cannot invalidate an interactive result.
    let _ = blocks.flush();
    let label = match dense.as_ref().map(|engine| engine.label(path)).transpose() {
        Ok(label) => label,
        Err(error) if plan.method == Method::Hybrid => {
            fallback = Some(Failure::Model(error));
            dense = None;
            None
        }
        Err(error) => return Err(Failure::Model(error)),
    };
    let (scores, reused) = dense
        .map(|d| {
            d.session.park();
            (d.scores, d.reused)
        })
        .unwrap_or_default();
    let total = candidates.papers.len() + candidates.positions.len();
    let rows = candidates.finish(path, &files, &scores, stop)?;
    Ok(Output {
        rows,
        files,
        total,
        model: label,
        fallback,
        reused,
    })
}

#[cfg(test)]
fn cached_features(
    path: &Path,
    papers: &[reference_domain::Reference],
) -> Result<Option<index::Features>, String> {
    index::cached_features_while(path, papers, &|| false)
}
