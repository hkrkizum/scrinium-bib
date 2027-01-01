//! Reproducible exploration of one scoped set of papers. A result always
//! refers to its input row; clustering never changes a screening decision.

use crate::{
    ReferenceId,
    discovery::{fold, tokenize},
    project::ResearchSnapshot,
    research::{Decision, ResearchAction, ResearchRow},
    worksheet::{Cell, FieldKind},
};
use std::collections::{BTreeMap, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};

/// Explicit screening state when the analysis started.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Label {
    /// Positive training example.
    Include,
    /// Negative training example.
    Exclude,
    /// Respect the decision to defer this paper.
    Hold,
    /// Eligible for prioritization, but never for training.
    Unreviewed,
}

/// Exploratory coordinates and advisory groups. Group IDs are zero-based
/// and local to the current analysis, not stable topic identifiers.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Point {
    /// First principal component in [-1, 1].
    pub x: f32,
    /// Second component, scaled by the same factor as the first.
    pub y: f32,
    /// Spherical k-means assignment for nonempty papers.
    pub group: Option<usize>,
    /// Dense map region, absent for noise.
    pub density: Option<usize>,
    /// Advisory ranking score, not a calibrated probability of eligibility.
    pub priority: Option<f32>,
}

/// Translate only the current screening decision to a training label.
pub fn label(row: &ResearchRow) -> Label {
    match &row.latest.action {
        ResearchAction::Screened(a) => match a.decision() {
            Decision::Include => Label::Include,
            Decision::Exclude => Label::Exclude,
            Decision::Hold => Label::Hold,
        },
        ResearchAction::Joined => Label::Unreviewed,
        ResearchAction::Removed => Label::Hold,
    }
}

/// Explicit links only, restricted to visible columns and reports in the scope.
pub fn connections(
    book: &ResearchSnapshot,
    rows: &[ResearchRow],
) -> Vec<(ReferenceId, ReferenceId, String)> {
    let targets = rows
        .iter()
        .map(|r| (r.latest.report.citation_id(), r.work))
        .collect::<HashMap<_, _>>();
    let mut links = Vec::new();
    for f in book
        .fields
        .iter()
        .filter(|f| !f.spec.hidden && f.spec.kind == FieldKind::Reference)
    {
        for row in rows {
            if let Some(Cell::Value(id)) = book.cells.get(&(row.latest.report, f.id))
                && let Some(&to) = targets.get(id)
            {
                links.push((row.work, to, f.spec.name.clone()));
            }
        }
    }
    links
}

/// A proposed theme cannot replace a human observation.
pub fn eligible(value: Option<&Cell>) -> bool {
    matches!(value, None | Some(Cell::Empty))
}

/// Ranking of unreviewed reports with a usable score, highest first.
pub fn priority(points: &[Point]) -> Vec<usize> {
    let mut ranked = points
        .iter()
        .enumerate()
        .filter_map(|(i, p)| p.priority.map(|s| (i, s)))
        .collect::<Vec<_>>();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
    ranked.into_iter().map(|(i, _)| i).collect()
}

/// Fallback when no local model is selected. Compute exact document
/// frequencies over folded search tokens, then project sparse TF-IDF onto
/// 512 signed hash buckets. The representation is local to this corpus.
pub fn tfidf(texts: &[String]) -> Vec<Vec<f32>> {
    tfidf_while(texts, &|| false).unwrap_or_default()
}

/// Discard both passes of lexical features when a newer request supersedes this one.
pub fn tfidf_while(texts: &[String], stopped: &dyn Fn() -> bool) -> Option<Vec<Vec<f32>>> {
    const WIDTH: usize = 512;
    let mut folded = Vec::with_capacity(texts.len());
    for text in texts {
        if stopped() {
            return None;
        }
        folded.push(fold(text));
    }
    let mut frequency = HashMap::new();
    let counts = |s| {
        let mut terms = BTreeMap::new();
        tokenize(s, false, |token| {
            *terms.entry(token).or_insert(0_usize) += 1
        });
        terms
    };
    for text in &folded {
        if stopped() {
            return None;
        }
        for token in counts(text).keys() {
            *frequency.entry(*token).or_insert(0_usize) += 1;
        }
    }
    folded
        .iter()
        .map(|text| {
            if stopped() {
                return None;
            }
            let mut row = vec![0.0; WIDTH];
            for (term, count) in counts(text) {
                let mut hash = DefaultHasher::new();
                term.hash(&mut hash);
                let code = hash.finish();
                let sign = if code >> 63 == 0 { 1.0 } else { -1.0 };
                let idf = ((texts.len() + 1) as f64 / (frequency[term] + 1) as f64).ln() + 1.0;
                row[(code as usize) % WIDTH] += sign * (1.0 + (count as f64).ln()) * idf;
            }
            normalize(&mut row);
            Some(row.into_iter().map(|x| x as f32).collect())
        })
        .collect()
}

fn dot(a: &[f64], b: &[f64]) -> f64 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

fn add(target: &mut [f64], row: &[f64], scale: f64) {
    for (y, x) in target.iter_mut().zip(row) {
        *y += scale * x;
    }
}

fn normalize(row: &mut [f64]) -> bool {
    let norm = dot(row, row).sqrt();
    if norm <= 1e-12 {
        return false;
    }
    for value in row {
        *value /= norm;
    }
    true
}

struct Sample {
    index: usize,
    unit: Vec<f64>,
}

// Multiply by the centered covariance matrix without constructing it.
// Deflate the second axis at every step to stay orthogonal to the first.
fn axis(
    rows: &[Sample],
    mean: &[f64],
    first: &[f64],
    stopped: &dyn Fn() -> bool,
) -> Option<Vec<f64>> {
    let phase = if first.is_empty() { 0.0 } else { 1.0 };
    let mut v: Vec<_> = (1..=mean.len())
        .map(|j| (j as f64 * 1.618 + phase).sin())
        .collect();
    let overlap = dot(&v, first);
    add(&mut v, first, -overlap);
    normalize(&mut v);
    for _ in 0..20 {
        let mut next = vec![0.0; mean.len()];
        let shift = dot(&v, mean);
        for r in rows {
            if stopped() {
                return None;
            }
            let score = dot(&v, &r.unit) - shift;
            for ((target, value), center) in next.iter_mut().zip(&r.unit).zip(mean) {
                *target += (value - center) * score;
            }
        }
        let overlap = dot(&next, first);
        add(&mut next, first, -overlap);
        if !normalize(&mut next) {
            next.fill(0.0);
            return Some(next);
        }
        if dot(&v, &next) > 1.0 - 1e-8 {
            return Some(next);
        }
        v = next;
    }
    Some(v)
}

fn project(rows: &[Sample], points: &mut [Point], stopped: &dyn Fn() -> bool) -> Option<()> {
    let mut mean = vec![0.0; rows[0].unit.len()];
    for row in rows {
        add(&mut mean, &row.unit, 1.0);
    }
    for value in &mut mean {
        *value /= rows.len() as f64;
    }
    let first = axis(rows, &mean, &[], stopped)?;
    let second = axis(rows, &mean, &first, stopped)?;
    let shift = (dot(&first, &mean), dot(&second, &mean));
    let mut scale = 0.0_f32;
    for row in rows {
        let p = &mut points[row.index];
        p.x = (dot(&first, &row.unit) - shift.0) as f32;
        p.y = (dot(&second, &row.unit) - shift.1) as f32;
        scale = scale.max(p.x.abs()).max(p.y.abs());
    }
    if scale > 1e-8 {
        for p in points {
            p.x /= scale;
            p.y /= scale;
        }
    }
    Some(())
}

// Deterministic farthest-first centers followed by spherical Lloyd steps.
// Fit on a bounded sample for large reviews, then assign every report.
fn themes(
    rows: &[Sample],
    k: usize,
    points: &mut [Point],
    stopped: &dyn Fn() -> bool,
) -> Option<()> {
    // Seed from every row so the sample cannot hide a rare theme.
    let fit: Vec<_> = rows
        .chunks(rows.len().div_ceil(1024))
        .enumerate()
        .map(|(i, chunk)| &chunk[i % chunk.len()])
        .collect();
    let mut centers = vec![rows[0].unit.clone()];
    let mut nearest = vec![-2.0_f64; rows.len()];
    while centers.len() < k {
        let newest = &centers[centers.len() - 1];
        let mut worst = 0;
        for (i, r) in rows.iter().enumerate() {
            if stopped() {
                return None;
            }
            nearest[i] = nearest[i].max(dot(&r.unit, newest));
            if nearest[i] < nearest[worst] {
                worst = i;
            }
        }
        if nearest[worst] >= 1.0 - 1e-10 {
            break;
        }
        centers.push(rows[worst].unit.clone());
    }
    let best = |r: &Sample, centers: &[Vec<f64>]| {
        let mut group = 0;
        let mut score = f64::NEG_INFINITY;
        for (i, center) in centers.iter().enumerate() {
            let similarity = dot(&r.unit, center);
            if similarity > score {
                group = i;
                score = similarity;
            }
        }
        group
    };
    let mut previous = vec![None; fit.len()];
    for _ in 0..16 {
        let mut changed = false;
        let mut sums = vec![vec![0.0; centers[0].len()]; centers.len()];
        for (row, old) in fit.iter().zip(&mut previous) {
            if stopped() {
                return None;
            }
            let group = best(row, &centers);
            changed |= *old != Some(group);
            *old = Some(group);
            add(&mut sums[group], &row.unit, 1.0);
        }
        if !changed {
            break;
        }
        for (center, mut total) in centers.iter_mut().zip(sums) {
            if normalize(&mut total) {
                *center = total;
            }
        }
    }
    for row in rows {
        if stopped() {
            return None;
        }
        points[row.index].group = Some(best(row, &centers));
    }
    Some(())
}

// Density is descriptive of the displayed map, not the embedding space.
// Use occupied cells, including their eight neighbors, to bound work even
// when thousands of reports project to exactly the same coordinates.
fn regions(rows: &[Sample], points: &mut [Point]) {
    let bin = |p: &Point| ((p.x * 10.0).round() as i32, (p.y * 10.0).round() as i32);
    let neighbors = |(x, y): (i32, i32)| {
        (x - 1..=x + 1).flat_map(move |i| (y - 1..=y + 1).map(move |j| (i, j)))
    };
    let mut counts = BTreeMap::new();
    for row in rows {
        *counts.entry(bin(&points[row.index])).or_insert(0_usize) += 1;
    }
    let mut dense: std::collections::BTreeSet<_> = counts
        .keys()
        .copied()
        .filter(|&cell| {
            neighbors(cell)
                .filter_map(|other| counts.get(&other))
                .sum::<usize>()
                >= 3
        })
        .collect();
    let mut regions = BTreeMap::new();
    let mut id = 0;
    while let Some(seed) = dense.pop_first() {
        let mut stack = vec![seed];
        while let Some(cell) = stack.pop() {
            regions.insert(cell, id);
            stack.extend(neighbors(cell).filter(|other| dense.remove(other)));
        }
        id += 1;
    }
    for row in rows {
        let p = &mut points[row.index];
        p.density = regions.get(&bin(p)).copied();
    }
}

fn sigmoid(x: f64) -> f64 {
    1.0 / (1.0 + (-x).exp())
}

// Balanced logistic regression. Equal total weight per class limits the
// effect of many early exclusions. Hold and Unreviewed never enter the fit.
fn prioritize(
    rows: &[Sample],
    labels: &[Label],
    points: &mut [Point],
    stopped: &dyn Fn() -> bool,
) -> Option<()> {
    let mut examples = Vec::new();
    let mut counts = [0_usize; 2];
    for r in rows {
        let class = match labels[r.index] {
            Label::Include => 1,
            Label::Exclude => 0,
            _ => continue,
        };
        counts[class] += 1;
        examples.push((&r.unit, class));
    }
    if counts.contains(&0) {
        return Some(());
    }
    let mut weights = vec![0.0; rows[0].unit.len()];
    let mut bias = 0.0;
    for _ in 0..32 {
        let mut gradient = vec![0.0; weights.len()];
        let mut intercept = 0.0;
        for &(x, class) in &examples {
            if stopped() {
                return None;
            }
            let residual = class as f64 - sigmoid(dot(&weights, x) + bias);
            let delta = residual * 0.5 / counts[class] as f64;
            add(&mut gradient, x, delta);
            intercept += delta;
        }
        // Step size 2, L2 penalty 0.05 on coefficients only.
        for (w, g) in weights.iter_mut().zip(gradient) {
            *w += 2.0 * (g - 0.05 * *w);
        }
        bias += 2.0 * intercept;
    }
    for r in rows {
        if labels[r.index] == Label::Unreviewed {
            points[r.index].priority = Some(sigmoid(dot(&weights, &r.unit) + bias) as f32);
        }
    }
    Some(())
}

/// Explore one aligned, single-generation corpus. Invalid shapes, nonfinite
/// coordinates or a requested cluster count outside 1..=32 return None.
/// Zero vectors retain their place but do not participate in analysis.
pub fn analyze(vectors: &[Vec<f32>], labels: &[Label], k: usize) -> Option<Vec<Point>> {
    analyze_while(vectors, labels, k, &|| false)
}

/// Stop during projection, clustering or priority training. Partial results are never valid.
pub fn analyze_while(
    vectors: &[Vec<f32>],
    labels: &[Label],
    k: usize,
    stopped: &dyn Fn() -> bool,
) -> Option<Vec<Point>> {
    if vectors.len() != labels.len() || !(1..=32).contains(&k) {
        return None;
    }
    let mut rows = Vec::new();
    for (index, vector) in vectors.iter().enumerate() {
        if stopped() || vector.len() != vectors[0].len() || !vector.iter().all(|v| v.is_finite()) {
            return None;
        }
        let mut unit: Vec<_> = vector.iter().map(|v| f64::from(*v)).collect();
        if normalize(&mut unit) {
            rows.push(Sample { index, unit });
        }
    }
    let mut points = vec![Point::default(); vectors.len()];
    if !rows.is_empty() {
        project(&rows, &mut points, stopped)?;
        themes(&rows, k, &mut points, stopped)?;
        regions(&rows, &mut points);
        prioritize(&rows, labels, &mut points, stopped)?;
    }
    Some(points)
}

#[cfg(test)]
mod tests {
    use super::Label::{Exclude, Hold, Include, Unreviewed};
    use super::*;

    #[test]
    fn interruption_during_projection_discards_partial_assignments() {
        let checks = std::cell::Cell::new(0);
        let stopped = || {
            checks.set(checks.get() + 1);
            checks.get() > 130
        };
        assert!(analyze_while(&vec![vec![1., 2.]; 128], &[Unreviewed; 128], 4, &stopped).is_none());
        assert_eq!(checks.get(), 131);
        assert!(tfidf_while(&["text".into()], &|| true).is_none());
    }

    #[test]
    fn lexical_vectors_share_search_tokenization_and_downweight_common_terms() {
        let rows = tfidf(&[
            "alpha trial".into(),
            "TRIAL alpha".into(),
            "trial control".into(),
            "\u{7761}\u{7720}\u{969c}\u{5bb3}".into(),
            "\u{7761}\u{7720}".into(),
            " ... ".into(),
        ]);
        assert_eq!(rows[0], rows[1]);
        let dot = |i: usize, j: usize| {
            rows[i]
                .iter()
                .zip(&rows[j])
                .map(|(a, b)| a * b)
                .sum::<f32>()
        };
        assert!((dot(0, 0) - 1.0).abs() < 1e-5);
        assert!((0.0..0.5).contains(&dot(0, 2)) && dot(0, 2) > 0.0);
        assert!(dot(3, 4) > 0.0);
        assert_eq!(dot(5, 5), 0.0);
    }

    #[test]
    fn invalid_input_never_misaligns_a_project_or_invents_evidence() {
        assert_eq!(analyze(&[], &[], 3), Some(vec![]));
        let labels = [Include, Exclude];
        assert_eq!(analyze(&[vec![1.0]], &labels, 1), None);
        assert_eq!(analyze(&[vec![1.0], vec![1.0, 2.0]], &labels, 2), None);
        assert_eq!(analyze(&[vec![1.0], vec![f32::NAN]], &labels, 2), None);
        assert_eq!(analyze(&[vec![f32::INFINITY]], &[Hold], 1), None);
        assert_eq!(analyze(&[vec![1.0]], &[Hold], 0), None);
        assert_eq!(analyze(&[vec![1.0]], &[Hold], 33), None);
        assert_eq!(
            analyze(&[vec![], vec![]], &labels, 5),
            Some(vec![Point::default(); 2])
        );
    }

    #[test]
    fn collinear_documents_have_only_one_principal_axis() -> Result<(), &'static str> {
        let docs = vec![
            vec![3.0, 4.0],
            vec![0.0, 0.0],
            vec![-3.0, -4.0],
            vec![6.0, 8.0],
        ];
        let points = analyze(&docs, &[Unreviewed; 4], 4).ok_or("map")?;
        assert_eq!(points[0], points[3]);
        assert_eq!(points[1], Point::default());
        assert_ne!(points[0].group, points[2].group);
        assert!(points.iter().all(|p| p.y.abs() < 1e-5));
        assert!((points[0].x * 2.0 + points[2].x).abs() < 1e-5);
        assert!(points[2].x.abs() > 0.99);
        Ok(())
    }

    #[test]
    fn stable_groups_and_density_preserve_isolated_documents_as_noise() -> Result<(), &'static str>
    {
        let docs = vec![
            vec![1.0, 0.01],
            vec![1.0, 0.0],
            vec![1.0, -0.01],
            vec![-1.0, 0.01],
            vec![-1.0, 0.0],
            vec![-1.0, -0.01],
            vec![0.0, 1.0],
        ];
        let points = analyze(&docs, &[Unreviewed; 7], 3).ok_or("map")?;
        assert_eq!(Some(points.clone()), analyze(&docs, &[Unreviewed; 7], 3));
        for block in [&points[..3], &points[3..6]] {
            assert!(block[0].density.is_some());
            assert!(
                block
                    .iter()
                    .all(|p| p.density == block[0].density && p.group == block[0].group)
            );
        }
        assert_ne!(points[0].density, points[3].density);
        assert_eq!(points[6].density, None);
        assert!(points[6].y.abs() > 0.7);
        assert!(points.iter().all(|p| p.x.abs() <= 1.0 && p.y.abs() <= 1.0));
        Ok(())
    }

    #[test]
    fn held_out_labels_are_never_passed_to_training_and_revisions_reverse_priority()
    -> Result<(), &'static str> {
        let docs = vec![
            vec![1.0, 0.0],
            vec![0.0, 1.0],
            vec![1.0, 0.0],
            vec![0.1, 1.0],
            vec![0.9, 0.1],
            vec![0.0, 0.0],
        ];
        let rank = |a, b| -> Result<Vec<usize>, &'static str> {
            let labels = [a, b, Hold, Unreviewed, Unreviewed, Unreviewed];
            let points = analyze(&docs, &labels, 2).ok_or("classify")?;
            let mut scored: Vec<_> = points
                .iter()
                .enumerate()
                .filter_map(|(i, p)| Some((i, p.priority?)))
                .collect();
            scored.sort_by(|a, b| b.1.total_cmp(&a.1));
            Ok(scored.into_iter().map(|row| row.0).collect())
        };
        assert!(rank(Include, Hold)?.is_empty());
        assert!(rank(Exclude, Exclude)?.is_empty());
        assert_eq!(rank(Include, Exclude)?, [4, 3]);
        assert_eq!(rank(Exclude, Include)?, [3, 4]);
        Ok(())
    }

    #[test]
    fn periodic_input_cannot_hide_a_whole_theme_from_center_initialization()
    -> Result<(), &'static str> {
        let docs: Vec<_> = (0..2048)
            .map(|n| {
                if n % 2 == 0 {
                    vec![1.0, 0.0]
                } else {
                    vec![0.0, 1.0]
                }
            })
            .collect();
        let points = analyze(&docs, &[Unreviewed; 2048], 2).ok_or("topics")?;
        assert_ne!(points[0].group, points[1].group);
        Ok(())
    }

    #[test]
    fn identical_vectors_use_one_cluster_and_a_finite_center() -> Result<(), &'static str> {
        let docs = vec![vec![1.0, 2.0, 3.0]; 6];
        let points = analyze(&docs, &[Unreviewed; 6], 10).ok_or("identical")?;
        assert!(
            points
                .iter()
                .all(|p| p.group == Some(0) && p.density == Some(0))
        );
        assert!(points.iter().all(|p| p.x == 0.0 && p.y == 0.0));
        Ok(())
    }
}
