//! Keep previous generations readable until the entire staging set is verified.
use super::{
    corpus::{self, Corpus, Item},
    engine::{Encoder, Worker},
    model::{Model, digest, unit},
};
use reference_domain::ReferenceId;
use reference_storage::vectors::Cache;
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
}
pub(crate) struct Stats {
    pub total: usize,
    pub reused: usize,
}

pub(crate) fn active(path: &Path) -> Result<Option<Model>, String> {
    if !Cache::exists(path) {
        return Ok(None);
    }
    let cache = Cache::open(path).map_err(|e| e.to_string())?;
    let Some(data) = cache.active().map_err(|e| e.to_string())? else {
        return Ok(None);
    };
    let m: Model = serde_json::from_str(&data).map_err(|e| e.to_string())?;
    if cache.active_generation().map_err(|e| e.to_string())? != Some(m.generation()?) {
        return Err("Invalid model generation".into());
    }
    Ok(Some(m))
}

pub(crate) struct Features {
    pub label: String,
    pub rows: Vec<Vec<f32>>,
}

// Analysis never starts a worker or silently combines lexical and neural
// coordinates. Reuse the search generation only for an exact input match.
pub(crate) fn cached_features(
    path: &Path,
    papers: &[reference_domain::Reference],
) -> Result<Option<Features>, String> {
    let Some(model) = active(path)? else {
        return Ok(None);
    };
    let generation = model.generation()?;
    let cache = Cache::open(path).map_err(|e| e.to_string())?;
    let mut rows = Vec::with_capacity(papers.len());
    for paper in papers {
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

fn all(
    path: &Path,
    model: &Model,
    ids: &[ReferenceId],
    pdf: bool,
    stop: &AtomicBool,
) -> Result<Vec<Item>, String> {
    let mut items = corpus::collect(path, Corpus::Brief, ids, "", stop, width(model))?;
    if pdf {
        items.extend(corpus::collect(
            path,
            Corpus::Pages,
            ids,
            "",
            stop,
            width(model),
        )?);
    }
    Ok(items)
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
) -> Result<Probe, String> {
    m.validate()?;
    let count = all(path, m, ids, pdf, stop)?.len();
    let bytes = cost(m.dimension, count);
    let start = Instant::now();
    let worker = Worker::start(m, stop)?;
    Ok(Probe {
        count,
        pages: count.saturating_sub(ids.len()),
        bytes,
        peak: worker.peak_mib,
        millis: start.elapsed().as_millis(),
    })
}

fn fingerprints(items: &[Item], recommend: bool) -> Vec<(String, String)> {
    let role = if recommend { "similar" } else { "search" };
    items
        .iter()
        .map(|item| (format!("{role}:{}", item.key), digest(item.text.as_bytes())))
        .collect()
}

pub(super) struct Session<'a> {
    pub worker: Worker,
    pub profile: &'a Model,
    cache: Cache,
    gen_id: String,
    path: &'a Path,
    stop: &'a AtomicBool,
}

impl<'a> Session<'a> {
    pub fn open(path: &'a Path, m: &'a Model, stop: &'a AtomicBool) -> Result<Self, String> {
        let gen_id = m.generation()?;
        // Snapshot the selection before loading weights. The cache checks it
        // under its write lock before each checkpoint and eventual activation.
        let cache = Cache::open(path).map_err(|e| e.to_string())?;
        let worker = Worker::start(m, stop)?;
        Ok(Self {
            worker,
            profile: m,
            cache,
            gen_id,
            path,
            stop,
        })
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
        for (i, (key, stamp)) in keys.iter().enumerate() {
            self.check()?;
            if let Some(v) = self
                .cache
                .get(&self.gen_id, key, stamp, m.dimension)
                .map_err(|e| e.to_string())?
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
        for chunk in missing.chunks(m.batch) {
            self.check()?;
            let texts: Vec<_> = chunk
                .iter()
                .map(|&i| format!("{prefix}{}", items[i].text))
                .collect();
            let rows = self.worker.encode(&texts, self.stop)?;
            for (&i, v) in chunk.iter().zip(rows) {
                self.check()?;
                let (key, stamp) = &keys[i];
                self.cache
                    .put(&self.gen_id, key, stamp, &v)
                    .map_err(|e| e.to_string())?;
                consume(i, &v);
                completed += 1;
                progress(completed, items.len());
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
    m: &Model,
    ids: &[ReferenceId],
    pdf: bool,
    stop: &AtomicBool,
    progress: impl FnMut(usize, usize),
) -> Result<Stats, String> {
    let mut session = Session::open(path, m, stop)?;
    let items = all(path, m, ids, pdf, stop)?;
    let stats = session.scan(&items, false, progress, |_, _| {})?;
    let expected = fingerprints(&items, false);
    drop(items);
    if expected != fingerprints(&all(path, m, ids, pdf, stop)?, false) {
        return Err("Library or model changed. Reload and resume.".into());
    }
    session.check()?;
    let profile = serde_json::to_string(m).map_err(|e| e.to_string())?;
    session
        .cache
        .activate(&session.gen_id, &profile, &expected)
        .map_err(|e| e.to_string())?;
    Ok(stats)
}

#[cfg(test)]
mod tests {
    #[test]
    fn check_free_space_before_writing_or_switching() {
        assert!(super::capacity(super::cost(384, 1000), 1000).is_err());
        assert!(super::capacity(super::cost(384, 1000), 10_000_000).is_ok());
    }
}
