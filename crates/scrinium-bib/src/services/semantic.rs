//! Offline inference, scoped retrieval and resumable library indexes.
pub(crate) mod atlas;
mod corpus;
mod engine;
mod index;
mod model;
#[cfg(test)]
mod tests;

use self::{corpus::Item, engine::Encoder, index::Session};
pub(crate) use self::{
    corpus::{Corpus, brief},
    index::cached_features,
    index::{Probe, active, install, prepare},
    model::Model,
};
use reference_domain::{
    ReferenceId,
    discovery::{Method, Passage, rank_scored},
};
use reference_storage::PdfHit;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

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
    pub page: Option<PdfHit>,
    pub lexical: Option<f64>,
    pub similarity: Option<f64>,
    pub terms: Vec<String>,
}

pub(crate) struct Output {
    pub rows: Vec<Found>,
    pub model: Option<String>,
    pub fallback: Option<String>,
    pub total: usize,
    pub reused: usize,
}

fn center(session: &mut Session<'_>, seeds: &[Item]) -> Result<Vec<f32>, String> {
    let mut mean = vec![0.; session.profile.dimension];
    session.scan(
        seeds,
        true,
        |_, _| {},
        |_, v| {
            for (x, y) in mean.iter_mut().zip(v) {
                *x += *y;
            }
        },
    )?;
    let norm = mean.iter().map(|x| x * x).sum::<f32>().sqrt();
    if norm <= 0. || !norm.is_finite() {
        return Err("Invalid seed embeddings".into());
    }
    for x in &mut mean {
        *x /= norm;
    }
    Ok(mean)
}

struct Dense {
    scores: Vec<Option<f64>>,
    reused: usize,
    label: String,
}

fn compare(
    path: &Path,
    model: &Model,
    term: &str,
    seeds: &[Item],
    items: &[Item],
    stop: &AtomicBool,
    progress: impl FnMut(usize, usize),
) -> Result<Dense, String> {
    let mut session = Session::open(path, model, stop)?;
    let query = if seeds.is_empty() {
        session
            .worker
            .encode(&[format!("{}{}", model.query_prefix, term)], stop)?
            .pop()
            .ok_or("Empty query")?
    } else {
        center(&mut session, seeds)?
    };
    let mut scores = vec![None; items.len()];
    let stats = session.scan(items, !seeds.is_empty(), progress, |i, v| {
        let dot = v
            .iter()
            .zip(&query)
            .map(|(x, y)| f64::from(*x) * f64::from(*y))
            .sum::<f64>();
        scores[i] = Some(dot.clamp(-1., 1.));
    })?;
    let generation = model.generation()?;
    if active(path)?.map(|m| m.generation()).transpose()?.as_ref() != Some(&generation) {
        return Err("Model selection changed. Search again.".into());
    }
    Ok(Dense {
        scores,
        reused: stats.reused,
        label: format!("{} / {}", model.label(), generation),
    })
}

pub(crate) fn run(
    path: &Path,
    plan: &Plan,
    ids: &[ReferenceId],
    stop: &AtomicBool,
    progress: impl FnMut(usize, usize),
) -> Result<Output, String> {
    let seeds = corpus::collect(path, Corpus::Brief, &plan.seeds, "", stop, 0)?;
    let term = if seeds.is_empty() {
        if plan.term.trim().is_empty() {
            return Err("Empty query".into());
        }
        plan.term.trim().to_owned()
    } else {
        seeds
            .iter()
            .map(|item| item.text.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let model = if plan.method == Method::Keywords {
        Ok(None)
    } else {
        active(path)
    };
    let width = model
        .as_ref()
        .ok()
        .and_then(Option::as_ref)
        .map_or(504, index::width);
    let mut items = corpus::collect(path, plan.source, ids, &term, stop, width)?;
    if !seeds.is_empty() {
        let omit: std::collections::HashSet<_> = plan.seeds.iter().copied().collect();
        items.retain(|i| !omit.contains(&i.work));
    }
    let mut fallback = None;
    let mut used = None;
    let mut reused = 0;
    let mut scores = Vec::new();
    if plan.method != Method::Keywords {
        let result = model
            .and_then(|m| m.ok_or_else(|| "No active model".to_owned()))
            .and_then(|m| compare(path, &m, &term, &seeds, &items, stop, progress));
        match result {
            Ok(out) => {
                scores = out.scores;
                used = Some(out.label);
                reused = out.reused;
            }
            Err(e) if plan.method == Method::Hybrid => fallback = Some(e),
            Err(e) => return Err(e),
        }
    }
    if stop.load(Ordering::Acquire) {
        return Err("Stopped".into());
    }
    for item in &mut items {
        if !item.extra.is_empty() {
            item.text.push(' ');
            item.text.push_str(&item.extra);
        }
    }
    let corpus: Vec<_> = items
        .iter()
        .map(|i| Passage {
            report: i.work.0,
            text: &i.text,
            vector: None,
            direct: i.direct,
        })
        .collect();
    let ranked = rank_scored(plan.method, &term, &scores, &corpus, 1001);
    let rows = ranked
        .into_iter()
        .map(|r| {
            let item = &mut items[r.index];
            let mut page = item.page.take();
            if let Some(hit) = &mut page {
                hit.quote = std::mem::take(&mut item.text);
            }
            Found {
                work: item.work,
                title: std::mem::take(&mut item.title),
                text: item.text.chars().take(180).collect(),
                direct: item.direct,
                page,
                lexical: r.lexical,
                similarity: r.similarity,
                terms: r.terms,
            }
        })
        .collect();
    Ok(Output {
        rows,
        total: items.len(),
        model: used,
        fallback,
        reused,
    })
}
