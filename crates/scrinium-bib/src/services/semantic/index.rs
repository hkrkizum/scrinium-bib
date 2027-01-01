//! Keep previous generations readable until the entire staging set is verified.
use super::{
    Failure, Inference,
    corpus::{self, Corpus, Item},
    engine::{Encoder, check_vectors},
    model::{Model, digest, unit},
};
use crate::services::child::WorkerProgram;
use reference_domain::ReferenceId;
use reference_storage::vectors::{Cache, Status};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

pub(crate) struct Probe {
    pub count: usize,
    pub pages: usize,
    pub bytes: u64,
    pub peak: u64,
    pub millis: u128,
    pub retained: Option<(u64, u64)>,
}
pub(crate) struct Stats {
    pub total: usize,
    pub reused: usize,
}

fn selection(path: &Path) -> Result<(Option<String>, Option<Model>), String> {
    parse(Cache::probe(path).map_err(|e| e.to_string())?)
}

/// Aggregate payload and background status for the settings panel.
pub(crate) struct Usage {
    pub active: u64,
    pub active_bytes: u64,
    pub retained: u64,
    pub retained_bytes: u64,
    pub pending: bool,
    pub failure: String,
}

/// A preview can travel through the UI, but only this service can authorize
/// deletion. A count and a byte total alone cannot identify the reviewed set.
pub(crate) struct Cleanup {
    receipt: reference_storage::vectors::Cleanup,
}

impl Cleanup {
    pub(crate) fn count(&self) -> usize {
        self.receipt.count()
    }

    pub(crate) fn bytes(&self) -> u64 {
        self.receipt.bytes()
    }

    fn approves(&self, candidate: &reference_storage::vectors::Cleanup) -> bool {
        &self.receipt == candidate
    }
}

pub(crate) struct Settings {
    pub model: Option<Model>,
    pub usage: Usage,
    revision: reference_storage::vectors::Revision,
}

pub(crate) fn settings(path: &Path) -> Result<Settings, Failure> {
    let (status, revision) = Cache::review(path)?;
    let model = parse(status)?.1;
    let usage = Cache::usage(path, &revision)?;
    Ok(Settings {
        model,
        revision,
        usage: Usage {
            active: usage.active,
            active_bytes: usage.active_bytes,
            retained: usage.retained,
            retained_bytes: usage.retained_bytes,
            pending: usage.pending,
            failure: usage.failure,
        },
    })
}

pub(super) fn parse(status: Status) -> Result<(Option<String>, Option<Model>), String> {
    match status {
        Status::Absent => Ok((None, None)),
        Status::Disabled { marker } => Ok((marker, None)),
        Status::Active {
            generation,
            profile,
        } => {
            let m: Model = serde_json::from_str(&profile).map_err(|e| e.to_string())?;
            if generation != m.generation()? {
                return Err("Invalid model generation".into());
            }
            Ok((Some(generation), Some(m)))
        }
    }
}

pub(crate) fn active(path: &Path) -> Result<Option<Model>, String> {
    Ok(selection(path)?.1)
}

pub(crate) fn generation(path: &Path) -> Result<Option<String>, String> {
    Ok(selection(path)?.0)
}

pub(crate) struct Features {
    pub label: String,
    pub rows: Vec<Vec<f32>>,
}

// Analysis never starts a worker or silently combines lexical and neural
// coordinates. Reuse the search generation only for an exact input match.
pub(super) fn cached_features_while(
    path: &Path,
    papers: &[reference_domain::Reference],
    stopped: &dyn Fn() -> bool,
) -> Result<Option<Features>, String> {
    let Some(model) = active(path)? else {
        return Ok(None);
    };
    let generation = model.generation()?;
    let cache = Cache::open(path).map_err(|e| e.to_string())?;
    let mut rows = Vec::with_capacity(papers.len());
    for paper in papers {
        if stopped() {
            return Err("Stopped".into());
        }
        let key = format!("search:paper:{}", paper.id.0);
        let stamp = digest(corpus::brief(paper).as_bytes());
        let row = cache
            .get(&generation, &key, &stamp, model.dimension)
            .map_err(|e| e.to_string())?
            .filter(|v| unit(v, model.dimension))
            .ok_or("Incomplete or stale title vectors")?;
        rows.push(row);
    }
    if cache
        .active_generation()
        .map_err(|e| e.to_string())?
        .as_ref()
        != Some(&generation)
    {
        return Err("Model selection changed".into());
    }
    Ok(Some(Features {
        label: model.label(),
        rows,
    }))
}

pub(super) fn width(model: &Model) -> usize {
    model.max_length.saturating_sub(8).clamp(8, 1200)
}

pub(crate) enum Change {
    Disable,
    Clear,
    Discard(String),
}

pub(crate) fn change(path: &Path, shown: &Settings, change: Change) -> Result<(), Failure> {
    let mut cache = Cache::open(path)?;
    if !cache.matches(&shown.revision) {
        return Err(Failure::Stale);
    }
    super::pool::clear();
    match change {
        Change::Disable => cache.disable()?,
        Change::Clear => cache.clear()?,
        Change::Discard(generation) => {
            if cache.active_generation()?.as_ref() == Some(&generation) {
                return Err(Failure::Protected);
            }
            cache.discard(&generation)?;
        }
    }
    Ok(())
}

// No worker or model files needed. Check all sources even when automatic
// PDF indexing is off, as explicit searches and recommendations may use them.
// On confirmation rescan the inputs and compare the exact set, not its size.
pub(crate) fn inspect(
    path: &Path,
    shown: &Settings,
    ids: &[ReferenceId],
    stop: &AtomicBool,
    approved: Option<&Cleanup>,
) -> Result<Cleanup, Failure> {
    let model = shown.model.as_ref().ok_or(Failure::NoModel)?;
    let mut cache = Cache::open(path)?;
    if !cache.matches(&shown.revision) {
        return Err(Failure::Stale);
    }
    let mut live = Vec::new();
    batches(path, model, ids, true, stop, |items| {
        live.extend(fingerprints(&items, false));
        live.extend(fingerprints(&items, true));
        Ok(())
    })?;
    let plan = cache.inspect(&live)?;
    if stop.load(Ordering::Acquire) {
        return Err(Failure::Stopped);
    }
    if let Some(previous) = approved {
        if !previous.approves(&plan) {
            return Err(Failure::Stale);
        }
        cache.prune(&plan)?;
    }
    Ok(Cleanup { receipt: plan })
}

pub(super) fn batches(
    path: &Path,
    model: &Model,
    ids: &[ReferenceId],
    pdf: bool,
    stop: &AtomicBool,
    mut handle: impl FnMut(Vec<Item>) -> Result<(), Failure>,
) -> Result<(), Failure> {
    corpus::visit(
        path,
        Corpus::Brief,
        ids,
        "",
        stop,
        width(model),
        &mut handle,
    )?;
    if pdf {
        corpus::visit(path, Corpus::Pages, ids, "", stop, width(model), handle)?;
    }
    Ok(())
}

fn cost(dimension: usize, n: usize) -> u64 {
    // Include fingerprints and allow for partially occupied SQLite pages.
    (dimension as u64 * 4 + 512)
        .saturating_mul(n as u64)
        .saturating_mul(2)
}

fn capacity(bytes: u64, free: u64) -> Result<(), String> {
    if free < bytes.saturating_add(1024 * 1024) {
        return Err("Insufficient free space for vectors".into());
    }
    Ok(())
}

pub(crate) fn prepare(
    path: &Path,
    m: &Model,
    ids: &[ReferenceId],
    pdf: bool,
    stop: &AtomicBool,
) -> Result<Probe, Failure> {
    Inference::new(path, WorkerProgram::default()).prepare(m, ids, pdf, stop)
}

impl Inference<'_> {
    /// Estimate storage and probe the requested model without activating it.
    pub fn prepare(
        &self,
        m: &Model,
        ids: &[ReferenceId],
        pdf: bool,
        stop: &AtomicBool,
    ) -> Result<Probe, Failure> {
        let path = self.path;
        m.validate()?;
        let mut pages = 0;
        if pdf {
            let db = reference_storage::SqliteStore::reader(path)?;
            db.visit_pdf_pages(ids, stop, |page| {
                pages += corpus::fragments(&page.quote, width(m)).len();
                Ok::<_, Failure>(())
            })?
            .ok_or(Failure::Stopped)?;
        }
        let count = ids.len() + pages;
        let bytes = cost(m.dimension, count);
        // Re-read after an interruption even if the form has remained open.
        let (_, revision) = Cache::review(path)?;
        let retained = Cache::usage(path, &revision)?.retained_generation(&m.generation()?);
        let start = Instant::now();
        let worker = super::pool::Lease::acquire_with(path, m, stop, &self.program)?;
        let peak = worker.peak();
        worker.park();
        Ok(Probe {
            retained,
            count,
            pages,
            bytes,
            peak,
            millis: start.elapsed().as_millis(),
        })
    }
}

fn fingerprints(items: &[Item], recommend: bool) -> Vec<(String, String)> {
    let role = if recommend { "similar" } else { "search" };
    items
        .iter()
        .map(|item| (format!("{role}:{}", item.key), digest(item.text.as_bytes())))
        .collect()
}

pub(super) type Factory<'a, E> = dyn Fn(&Path, &Model, &AtomicBool) -> Result<E, String> + 'a;

pub(super) struct Session<'a, E = super::pool::Lease> {
    worker: Option<E>,
    acquire: &'a Factory<'a, E>,
    pub profile: &'a Model,
    cache: Cache,
    gen_id: String,
    path: &'a Path,
    stop: &'a AtomicBool,
}

impl<'a> Session<'a> {
    pub fn open(path: &'a Path, m: &'a Model, stop: &'a AtomicBool) -> Result<Self, String> {
        Self::with_factory(path, m, stop, &super::pool::Lease::acquire)
    }

    pub(super) fn selected(&self) -> Result<Option<String>, Failure> {
        Ok(self.cache.active()?)
    }
}

impl<'a, E: Encoder> Session<'a, E> {
    pub(super) fn with_factory(
        path: &'a Path,
        m: &'a Model,
        stop: &'a AtomicBool,
        acquire: &'a Factory<'a, E>,
    ) -> Result<Self, String> {
        let gen_id = m.generation()?;
        // Snapshot the selection before loading weights. The cache checks it
        // under its write lock before each checkpoint and eventual activation.
        let cache = Cache::open(path).map_err(|e| e.to_string())?;
        Ok(Self {
            worker: None,
            acquire,
            profile: m,
            cache,
            gen_id,
            path,
            stop,
        })
    }

    fn encoder(&mut self) -> Result<&mut E, String> {
        self.check()?;
        match &mut self.worker {
            Some(encoder) => Ok(encoder),
            slot @ None => Ok(slot.insert((self.acquire)(self.path, self.profile, self.stop)?)),
        }
    }
    pub(super) fn encode(&mut self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        let stop = self.stop;
        let encoded = self.encoder()?.encode(texts, stop)?;
        self.check()?;
        check_vectors(encoded, texts.len(), self.profile.dimension)
    }
    pub(super) fn park(self) {
        if let Some(encoder) = self.worker {
            encoder.park();
        }
    }
    fn check(&self) -> Result<(), String> {
        if self.stop.load(Ordering::Acquire) {
            return Err("Stopped".into());
        }
        Ok(())
    }

    // Only one batch of vectors is resident. Progress counts fully committed
    // work, including cache hits. Never keep SQLite locked during inference.
    pub fn scan(
        &mut self,
        items: &[Item],
        recommend: bool,
        mut progress: impl FnMut(usize, usize),
        mut consume: impl FnMut(usize, &[f32]),
    ) -> Result<Stats, String> {
        let m = self.profile;
        let keys = fingerprints(items, recommend);
        let prefix = if recommend {
            &m.recommendation_prefix
        } else {
            &m.passage_prefix
        };
        let mut reused = 0;
        let mut completed = 0;
        let mut missing = Vec::new();
        self.check()?;
        let hits = self
            .cache
            .get_batch(&self.gen_id, &keys, m.dimension)
            .map_err(|e| e.to_string())?;
        for (i, hit) in hits.into_iter().enumerate() {
            self.check()?;
            if let Some(v) = hit
                && unit(&v, m.dimension)
            {
                consume(i, &v);
                reused += 1;
                completed += 1;
                progress(completed, items.len());
            } else {
                missing.push(i);
            }
        }
        if !missing.is_empty() {
            capacity(
                cost(m.dimension, missing.len()),
                fs4::available_space(self.path).map_err(|e| e.to_string())?,
            )?;
        }
        for chunk in missing.chunks(m.request_limit()) {
            self.check()?;
            let texts: Vec<_> = chunk
                .iter()
                .map(|&i| format!("{prefix}{}", items[i].text))
                .collect();
            let rows = self.encode(&texts)?;
            self.check()?;
            for (ids, vectors) in chunk.chunks(m.batch).zip(rows.chunks(m.batch)) {
                self.check()?;
                let entries = ids
                    .iter()
                    .zip(vectors)
                    .map(|(&i, row)| {
                        let (key, stamp) = &keys[i];
                        (key.as_str(), stamp.as_str(), row.as_slice())
                    })
                    .collect::<Vec<_>>();
                self.cache
                    .put_batch(&self.gen_id, &entries)
                    .map_err(|e| e.to_string())?;
                for (&i, v) in ids.iter().zip(vectors) {
                    self.check()?;
                    consume(i, v);
                    completed += 1;
                    progress(completed, items.len());
                }
            }
        }
        self.check()?;
        Ok(Stats {
            total: items.len(),
            reused,
        })
    }
}

pub(crate) fn install(
    path: &Path,
    shown: &Settings,
    m: &Model,
    ids: &[ReferenceId],
    pdf: bool,
    stop: &AtomicBool,
    progress: impl FnMut(usize, Option<usize>),
) -> Result<Stats, Failure> {
    Inference::new(path, WorkerProgram::default()).install(shown, m, ids, pdf, stop, progress)
}

impl Inference<'_> {
    /// Verify the reviewed generation, checkpoint batches and activate the complete set.
    pub fn install(
        &self,
        shown: &Settings,
        m: &Model,
        ids: &[ReferenceId],
        pdf: bool,
        stop: &AtomicBool,
        mut progress: impl FnMut(usize, Option<usize>),
    ) -> Result<Stats, Failure> {
        let path = self.path;
        let acquire = |p: &Path, model: &Model, signal: &AtomicBool| {
            super::pool::Lease::acquire_with(p, model, signal, &self.program)
        };
        let mut session = Session::with_factory(path, m, stop, &acquire)?;
        if !session.cache.matches(&shown.revision) {
            return Err(Failure::Stale);
        }
        // An explicit installation must validate the runtime even with a full cache.
        session.encoder()?;
        let mut expected = Vec::new();
        let mut reused = 0;
        batches(path, m, ids, pdf, stop, |items| {
            let previous = expected.len();
            let stats = session.scan(
                &items,
                false,
                |n, _| {
                    progress(previous + n, (!pdf).then_some(ids.len()));
                },
                |_, _| {},
            )?;
            reused += stats.reused;
            expected.extend(fingerprints(&items, false));
            Ok(())
        })?;
        // Recheck after the last inference, retaining only one set of keys.
        let mut seen = 0;
        batches(path, m, ids, pdf, stop, |items| {
            let end = seen + items.len();
            if expected.get(seen..end) != Some(fingerprints(&items, false).as_slice()) {
                return Err(Failure::Stale);
            }
            seen = end;
            Ok(())
        })?;
        if seen != expected.len() {
            return Err(Failure::Stale);
        }
        session.check()?;
        let profile = serde_json::to_string(m).map_err(|e| e.to_string())?;
        session
            .cache
            .activate(&session.gen_id, &profile, &expected)?;
        session.park();
        Ok(Stats {
            total: seen,
            reused,
        })
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_reopened_cache_must_still_match_the_displayed_settings()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::{Cache, Change, Failure, change, settings};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library");
        reference_storage::SqliteStore::open(&path)?;
        let first = settings(&path)?;
        Cache::open(&path)?.activate("other", "updated", &[])?;
        assert!(matches!(
            change(&path, &first, Change::Clear),
            Err(Failure::Stale)
        ));
        assert_eq!(Cache::open(&path)?.active()?.as_deref(), Some("updated"));
        Ok(())
    }

    #[test]
    fn cleanup_approval_matches_keys_even_when_counts_and_bytes_are_equal()
    -> Result<(), Box<dyn std::error::Error>> {
        use super::{Cache, Cleanup};
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library");
        reference_storage::SqliteStore::open(&path)?;
        let mut cache = Cache::open(&path)?;
        cache.activate("current", "profile", &[])?;
        cache.put("current", "a", "1", &[1.])?;
        cache.put("current", "b", "1", &[1.])?;
        let inspect = |cache: &mut Cache, key: &str| cache.inspect(&[(key.to_owned(), "1".into())]);
        let shown = Cleanup {
            receipt: inspect(&mut cache, "a")?,
        };
        let other = inspect(&mut cache, "b")?;
        assert_eq!(shown.count(), other.count());
        assert_eq!(shown.bytes(), other.bytes());
        assert!(!shown.approves(&other));
        assert!(shown.approves(&inspect(&mut cache, "a")?));
        Ok(())
    }

    #[test]
    fn check_free_space_before_writing_or_switching() {
        assert!(super::capacity(super::cost(384, 1000), 1000).is_err());
        assert!(super::capacity(super::cost(384, 1000), 10_000_000).is_ok());
    }
}
