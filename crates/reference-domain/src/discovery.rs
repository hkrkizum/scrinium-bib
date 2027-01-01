//! Exact search over a caller-selected scope, with at most one result per report.
use std::collections::BTreeMap;

/// Streaming sum of verified unit embeddings, normalized once per recommendation.
/// Batches have no statistical weight of their own.
pub struct Centroid {
    sum: Vec<f64>,
}

impl Centroid {
    /// Start a recommendation in the selected model's embedding space.
    pub fn new(dimension: usize) -> Self {
        Self {
            sum: vec![0.; dimension],
        }
    }

    /// Include one vote. A dimension mismatch invalidates the whole query.
    pub fn add(&mut self, vector: &[f32]) {
        if self.sum.len() != vector.len() {
            self.sum.clear();
            return;
        }
        for (x, &y) in self.sum.iter_mut().zip(vector) {
            *x += f64::from(y);
        }
    }

    /// Empty, cancelling, incompatible or non-finite votes have no direction.
    pub fn finish(self) -> Option<Vec<f32>> {
        let norm = self.sum.iter().map(|x| x * x).sum::<f64>().sqrt();
        (norm > 0. && norm.is_finite())
            .then(|| self.sum.into_iter().map(|x| (x / norm) as f32).collect())
    }
}

/// Score already normalized embeddings in the same coordinate space.
pub fn unit_cosine(a: &[f32], b: &[f32]) -> Option<f64> {
    if a.is_empty() || a.len() != b.len() {
        return None;
    }
    let dot = a
        .iter()
        .zip(b)
        .map(|(&x, &y)| f64::from(x) * f64::from(y))
        .sum::<f64>();
    dot.is_finite().then(|| dot.clamp(-1., 1.))
}

/// Which evidence should determine the ordering of reports.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Method {
    /// Cosine similarity between a query and each available passage vector.
    Semantic,
    /// Reciprocal rank fusion of BM25 and cosine search.
    Hybrid,
    /// BM25 on the passage text alone.
    Keywords,
}

/// A piece of text and its optional embedding in the query's vector space.
pub struct Passage<'a> {
    /// Stable identity of the report that owns this text.
    pub report: i64,
    /// Bibliographic text, a page fragment, or a note.
    pub text: &'a str,
    /// None for new, changed or otherwise unindexed text.
    pub vector: Option<&'a [f32]>,
    /// The caller has verified an exact identifier match for this passage.
    pub direct: bool,
}

/// The most relevant passage and the report's evidence in each ranking.
#[derive(Debug, PartialEq)]
pub struct Ranked {
    /// Position in the input slice. Exact identifiers take precedence.
    pub index: usize,
    /// Input position that supplied the BM25 score and matched terms.
    pub lexical_index: Option<usize>,
    /// Input position that supplied the cosine, independent of the BM25 winner.
    pub semantic_index: Option<usize>,
    /// Highest BM25 score among the report's matching passages.
    pub lexical: Option<f64>,
    /// Highest cosine in this report, possibly from a different passage.
    pub similarity: Option<f64>,
    /// Distinct query tokens present in the best lexical passage.
    pub terms: Vec<String>,
}

fn cjk(c: char) -> bool {
    matches!(c, '\u{3040}'..='\u{30ff}' | '\u{3400}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{20000}'..='\u{2fa1f}')
}

pub(crate) fn fold(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    text.chars()
        .map(|c| match c {
            '\u{ff01}'..='\u{ff5e}' => char::from_u32(c as u32 - 0xfee0).unwrap_or(c),
            _ => c,
        })
        .flat_map(char::to_lowercase)
        .collect()
}

// Keep Latin words intact, and take overlapping bigrams of unspaced Japanese.
// A single-character Japanese query can also match inside a longer run.
pub(crate) fn tokenize<'a>(text: &'a str, singles: bool, mut emit: impl FnMut(&'a str)) {
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        if !c.is_alphanumeric() {
            continue;
        }
        if cjk(c) {
            let mut previous = start;
            while let Some((i, next)) = chars.next_if(|&(_, ch)| ch.is_alphanumeric() && cjk(ch)) {
                if singles {
                    emit(&text[previous..i]);
                }
                emit(&text[previous..i + next.len_utf8()]);
                previous = i;
            }
            if singles || previous == start {
                emit(&text[previous..chars.peek().map_or(text.len(), |p| p.0)]);
            }
        } else {
            while chars
                .next_if(|&(_, ch)| ch.is_alphanumeric() && !cjk(ch))
                .is_some()
            {}
            emit(&text[start..chars.peek().map_or(text.len(), |p| p.0)]);
        }
    }
}

struct Hit {
    index: usize,
    score: f64,
    terms: Vec<String>,
}

struct Match {
    index: usize,
    length: usize,
    counts: BTreeMap<String, usize>,
}

/// Incremental statistics for a scoped search. Only query-term frequencies,
/// passage identities and direct matches survive a call to `push`.
pub struct Ranker {
    method: Method,
    ids: Vec<i64>,
    direct: BTreeMap<i64, usize>,
    df: BTreeMap<String, usize>,
    singles: bool,
    lengths: usize,
    matches: Vec<Match>,
}

impl Ranker {
    /// Prepare the keyword vocabulary before processing any pages.
    pub fn new(method: Method, term: &str) -> Self {
        let mut df = BTreeMap::new();
        if method != Method::Semantic {
            tokenize(&fold(term), false, |token| {
                df.insert(token.to_owned(), 0);
            });
        }
        let singles = df
            .keys()
            .any(|s| s.chars().count() == 1 && s.starts_with(cjk));
        Self {
            method,
            ids: Vec::new(),
            direct: BTreeMap::new(),
            df,
            singles,
            lengths: 0,
            matches: Vec::new(),
        }
    }

    /// Supply one passage. Positions in ranked results follow insertion order.
    pub fn push(&mut self, report: i64, text: &str, direct: bool) {
        let index = self.ids.len();
        self.ids.push(report);
        if direct {
            self.direct.entry(report).or_insert(index);
        }
        if self.df.is_empty() {
            return;
        }
        let mut length = 0;
        let mut counts = BTreeMap::<String, usize>::new();
        tokenize(&fold(text), self.singles, |token| {
            length += 1;
            if self.df.contains_key(token) {
                if let Some(n) = counts.get_mut(token) {
                    *n += 1;
                } else {
                    counts.insert(token.to_owned(), 1);
                }
            }
        });
        self.record(index, length, counts);
    }

    /// Single-character queries also need unigram counts inside CJK runs.
    pub fn singles(&self) -> bool {
        self.singles
    }

    /// Encode all term frequencies independently of any project or query.
    pub fn frequencies(text: &str, singles: bool) -> Vec<u8> {
        let folded = fold(text);
        let mut all = BTreeMap::<&str, u32>::new();
        tokenize(&folded, singles, |word| *all.entry(word).or_default() += 1);
        let mut data = Vec::with_capacity(folded.len());
        for (word, count) in all {
            data.extend_from_slice(&count.to_le_bytes());
            data.extend_from_slice(word.as_bytes());
            data.push(0);
        }
        data
    }

    /// Consume one complete cached passage. Malformed data leaves the ranker unchanged.
    pub fn push_index(&mut self, report: i64, mut bytes: &[u8], direct: bool) -> bool {
        let mut length = 0usize;
        let mut counts = BTreeMap::new();
        while !bytes.is_empty() {
            let Some((n, rest)) = bytes.split_first_chunk::<4>() else {
                return false;
            };
            let n = u32::from_le_bytes(*n) as usize;
            let Some(end) = rest.iter().position(|b| *b == 0) else {
                return false;
            };
            let Ok(token) = std::str::from_utf8(&rest[..end]) else {
                return false;
            };
            if token.is_empty() || n == 0 {
                return false;
            }
            let Some(total) = length.checked_add(n) else {
                return false;
            };
            length = total;
            if self.df.contains_key(token) {
                counts.insert(token.to_string(), n);
            }
            bytes = &rest[end + 1..];
        }
        let index = self.ids.len();
        self.ids.push(report);
        if direct {
            self.direct.entry(report).or_insert(index);
        }
        self.record(index, length, counts);
        true
    }

    fn record(&mut self, index: usize, length: usize, counts: BTreeMap<String, usize>) {
        self.lengths += length;
        if !counts.is_empty() {
            for keyword in counts.keys() {
                if let Some(df) = self.df.get_mut(keyword) {
                    *df += 1;
                }
            }
            self.matches.push(Match {
                index,
                length,
                counts,
            });
        }
    }

    fn bm25(&mut self) -> Vec<Hit> {
        let n = self.ids.len() as f64;
        let average = self.lengths as f64 / n;
        self.matches
            .drain(..)
            .map(
                |Match {
                     index,
                     length,
                     counts,
                 }| {
                    let bias = 1.2 * (0.25 + 0.75 * length as f64 / average);
                    let score = counts
                        .iter()
                        .map(|(word, &count)| {
                            let idf = ((n + 1.0) / (self.df[word] as f64 + 0.5)).ln();
                            let tf = count as f64;
                            idf * tf * 2.2 / (tf + bias)
                        })
                        .sum();
                    Hit {
                        index,
                        score,
                        terms: counts.into_keys().collect(),
                    }
                },
            )
            .collect()
    }

    /// Fuse complete, aligned cosine scores with the lexical ranking. Partial
    /// scores (for example after inference fails) are discarded as a unit.
    pub fn finish(self, scores: &[Option<f64>], limit: usize) -> Vec<Ranked> {
        let aligned = scores.len() == self.ids.len();
        self.finish_by(limit, |index| if aligned { scores[index] } else { None })
    }
}

#[derive(Default)]
struct Report {
    direct: Option<usize>,
    lexical: Option<Hit>,
    semantic: Option<Hit>,
    best: Option<(usize, usize)>,
    fused: f64,
}

fn merge(mut hits: Vec<Hit>, ids: &[i64], reports: &mut BTreeMap<i64, Report>, lexical: bool) {
    hits.sort_unstable_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| ids[a.index].cmp(&ids[b.index]))
            .then_with(|| a.index.cmp(&b.index))
    });
    let mut rank = 0;
    for hit in hits {
        let report = reports.entry(ids[hit.index]).or_default();
        let slot = if lexical {
            &mut report.lexical
        } else {
            &mut report.semantic
        };
        if slot.is_none() {
            // Other pages of the same paper neither add votes nor consume ranks.
            rank += 1;
            report.fused += 1.0 / (60.0 + rank as f64);
            if report.best.is_none_or(|(previous, _)| rank < previous) {
                report.best = Some((rank, hit.index));
            }
            *slot = Some(hit);
        }
    }
}

/// Rank an already scoped corpus, grouping hits before fusing and limiting.
/// The caller supplies only current vectors from one compatible model.
/// Missing embeddings remain eligible in keyword and hybrid search.
/// Ties prefer the lower report ID, then the earlier input passage.
pub fn rank(
    method: Method,
    term: &str,
    query: Option<&[f32]>,
    corpus: &[Passage<'_>],
    limit: usize,
) -> Vec<Ranked> {
    let query = query.unwrap_or_default();
    let norm = query
        .iter()
        .map(|&x| f64::from(x).powi(2))
        .sum::<f64>()
        .sqrt();
    collect(method, term, corpus).finish_by(limit, |index| {
        if norm == 0.0 || !norm.is_finite() {
            return None;
        }
        let vector = corpus[index].vector.filter(|v| v.len() == query.len())?;
        let mut dot = 0.0;
        let mut squared = 0.0;
        for (&x, &y) in vector.iter().zip(query) {
            let x = f64::from(x);
            dot += x * f64::from(y);
            squared += x * x;
        }
        Some(dot / (norm * squared.sqrt()))
    })
}

/// Rank passages whose cosines have been computed while streaming the index.
/// Supply one slot per passage in corpus order, including missing vectors.
/// A length mismatch discards the entire score stream. Passage vectors are
/// ignored, so keyword search can still run without any model data.
pub fn rank_scored(
    method: Method,
    term: &str,
    scores: &[Option<f64>],
    corpus: &[Passage<'_>],
    limit: usize,
) -> Vec<Ranked> {
    collect(method, term, corpus).finish(scores, limit)
}

fn collect(method: Method, term: &str, corpus: &[Passage<'_>]) -> Ranker {
    let mut ranker = Ranker::new(method, term);
    for p in corpus {
        ranker.push(p.report, p.text, p.direct);
    }
    ranker
}

impl Ranker {
    fn finish_by(mut self, limit: usize, similarity: impl Fn(usize) -> Option<f64>) -> Vec<Ranked> {
        if self.ids.is_empty() || limit == 0 {
            return Vec::new();
        }
        let mut reports = BTreeMap::<i64, Report>::new();
        for (&id, &index) in &self.direct {
            reports.entry(id).or_default().direct = Some(index);
        }
        if self.method != Method::Semantic {
            merge(self.bm25(), &self.ids, &mut reports, true);
        }
        if self.method != Method::Keywords {
            // Normalized FP32 vectors can yield a cosine just beyond +/-1.
            let hits = (0..self.ids.len())
                .filter_map(|index| {
                    let score = similarity(index)?;
                    (score.abs() <= 1.0 + 1e-5).then(|| Hit {
                        index,
                        score: score.clamp(-1.0, 1.0),
                        terms: Vec::new(),
                    })
                })
                .collect();
            merge(hits, &self.ids, &mut reports, false);
        }
        let mut sorted = reports.into_values().collect::<Vec<_>>();
        // Stable sort preserves report ID order when fusion scores tie.
        sorted.sort_by(|a, b| {
            b.direct
                .is_some()
                .cmp(&a.direct.is_some())
                .then_with(|| b.fused.total_cmp(&a.fused))
        });
        sorted
            .into_iter()
            .take(limit)
            .filter_map(|report| {
                let index = report
                    .direct
                    .or_else(|| report.best.map(|(_, index)| index))?;
                Some(Ranked {
                    index,
                    lexical_index: report.lexical.as_ref().map(|h| h.index),
                    semantic_index: report.semantic.as_ref().map(|h| h.index),
                    lexical: report.lexical.as_ref().map(|h| h.score),
                    similarity: report.semantic.map(|h| h.score),
                    terms: report.lexical.into_iter().flat_map(|h| h.terms).collect(),
                })
            })
            .collect()
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centroid_normalizes_after_all_votes_and_rejects_invalid_inputs() {
        let mut mean = Centroid::new(2);
        mean.add(&[1., 0.]);
        mean.add(&[1., 0.]);
        mean.add(&[0., 1.]);
        assert_eq!(
            mean.finish(),
            Some(vec![2. / 5_f32.sqrt(), 1. / 5_f32.sqrt()])
        );
        for other in [&[0.][..], &[-1., 0.], &[f32::NAN, 0.]] {
            let mut mean = Centroid::new(2);
            mean.add(&[1., 0.]);
            mean.add(other);
            assert!(mean.finish().is_none());
        }
        assert!(Centroid::new(2).finish().is_none());
    }

    fn part<'a>(report: i64, text: &'a str, vector: &'a [f32]) -> Passage<'a> {
        Passage {
            report,
            text,
            vector: (!vector.is_empty()).then_some(vector),
            direct: false,
        }
    }

    fn order(hits: &[Ranked]) -> Vec<usize> {
        hits.iter().map(|h| h.index).collect()
    }

    #[test]
    fn bm25_counts_each_query_term_once_and_returns_real_matches() {
        let corpus = [
            part(1, "red red", &[]),
            part(2, "red blue", &[1.0]),
            part(3, "redness white", &[]),
        ];
        let hits = rank(Method::Keywords, "RED red dark", Some(&[1.0]), &corpus, 10);
        assert_eq!(order(&hits), [0, 1]);
        let expected = (4.0_f64 / 2.5).ln() * 2.2 * 2.0 / 3.2;
        assert!(
            hits[0]
                .lexical
                .is_some_and(|v| (v - expected).abs() < 1e-10)
        );
        assert_eq!(hits[0].terms, ["red"]);
        assert_eq!(hits[1].similarity, None);
    }

    #[test]
    fn japanese_bigrams_match_runs_next_to_latin_text_and_single_character_queries() {
        let sleep = "\u{7761}\u{7720}";
        let corpus = [
            part(8, "REM\u{7761}\u{7720}\u{6642}\u{9593}", &[]),
            part(3, "\u{7761} / \u{7720}", &[]),
        ];
        let hits = rank(Method::Keywords, sleep, None, &corpus, 2);
        assert_eq!(order(&hits), [0]);
        assert_eq!(hits[0].terms, [sleep]);
        assert_eq!(
            order(&rank(Method::Keywords, "\u{9593}", None, &corpus, 2)),
            [0]
        );
        assert_eq!(order(&rank(Method::Keywords, "rem", None, &corpus, 2)), [0]);
    }

    #[test]
    fn fullwidth_latin_terms_match_ascii_and_equal_scores_keep_stable_ids() {
        let wide = "\u{ff2d}\u{ff32}\u{ff29}";
        let corpus = [
            part(42, "MRI", &[]),
            part(12, wide, &[]),
            part(12, "mri", &[]),
        ];
        for term in [wide, "MRI"] {
            let hits = rank(Method::Keywords, term, None, &corpus, 3);
            assert_eq!(order(&hits), [1, 0]);
            assert_eq!(hits[0].terms, ["mri"]);
        }
    }

    #[test]
    fn cosine_compares_different_lengths_by_angle_and_ignores_bad_vectors() {
        let corpus = [
            part(1, "", &[100.0, 100.0]),
            part(2, "", &[5.0, 0.0]),
            part(3, "word", &[]),
            part(4, "", &[f32::NAN, 1.0]),
            part(5, "", &[f32::INFINITY, 1.0]),
            part(6, "", &[0.0, 0.0]),
            part(7, "", &[1.0]),
            part(8, "", &[-1.0, 0.0]),
        ];
        let search = |q: &[f32]| rank(Method::Semantic, "word", Some(q), &corpus, 10);
        let hits = search(&[3.0, 0.0]);
        assert_eq!(order(&hits), [1, 0, 7]);
        assert_eq!(hits[0].similarity, Some(1.0));
        assert_eq!(hits[0].lexical, None);
        assert!(search(&[0.0, 0.0]).is_empty());
        assert!(search(&[0.0, f32::NAN]).is_empty());
    }

    #[test]
    fn rrf_combines_reports_before_truncation_even_if_pages_and_winners_differ() {
        let corpus = [
            part(2, "control group", &[1.0, 0.0]),
            part(1, "sleep sleep", &[]),
            part(1, "sleep sleep", &[]),
            part(2, "control group", &[1.0, 0.0]),
            part(3, "sleep study", &[]),
            part(3, "study summary", &[3.0, 4.0]),
        ];
        let hits = rank(Method::Hybrid, "sleep", Some(&[1.0, 0.0]), &corpus, 2);
        assert_eq!(order(&hits), [4, 1]);
        assert_eq!(hits[0].terms, ["sleep"]);
        assert_eq!(hits[0].similarity, Some(0.6));
        assert_eq!(hits[1].similarity, None);
        let hits = rank(Method::Hybrid, "sleep", None, &corpus, 10);
        assert_eq!(hits, rank(Method::Keywords, "sleep", None, &corpus, 10));
    }

    #[test]
    fn hybrid_keeps_each_winning_passage_when_cosine_outranks_the_term() {
        let corpus = [
            part(1, "sleep sleep sleep", &[0., 1.]),
            part(2, "sleep study", &[0., 1.]),
            part(2, "other topic", &[1., 0.]),
            part(3, "control", &[0.6, 0.8]),
        ];
        let hits = rank(Method::Hybrid, "sleep", Some(&[1., 0.]), &corpus, 3);
        let best = &hits[0];
        assert_eq!(best.index, 2);
        assert_eq!(best.lexical_index, Some(1));
        assert_eq!(best.terms, ["sleep"]);
        assert_eq!(best.semantic_index, Some(2));
        assert_eq!(best.similarity, Some(1.));
        let keywords = rank(Method::Keywords, "sleep", None, &corpus, 2);
        assert_eq!(keywords[0].semantic_index, None);
        assert_eq!(keywords[0].lexical_index, Some(0));
    }

    #[test]
    fn streamed_cosines_reproduce_in_memory_rankings_including_missing_pages() {
        let corpus = [
            part(5, "sleep", &[]),
            part(3, "sleep study", &[3.0, 4.0]),
            part(3, "other page", &[1.0, 0.0]),
            part(4, "control", &[0.0, 1.0]),
        ];
        let streamed = [
            part(5, "sleep", &[]),
            part(3, "sleep study", &[]),
            part(3, "other page", &[]),
            part(4, "control", &[]),
        ];
        let scores = [None, Some(0.6), Some(1.0), Some(0.0)];
        for method in [Method::Keywords, Method::Semantic, Method::Hybrid] {
            assert_eq!(
                rank_scored(method, "sleep", &scores, &streamed, 4),
                rank(method, "sleep", Some(&[1.0, 0.0]), &corpus, 4)
            );
        }
    }

    #[test]
    fn incremental_ranking_accepts_temporary_pages_and_discards_partial_cosines() {
        let mut stream = Ranker::new(Method::Hybrid, "sleep");
        for (report, text) in [(1, "sleep"), (2, "sleep study"), (2, "other topic")] {
            let temporary = text.to_owned();
            stream.push(report, &temporary, false);
        }
        let hits = stream.finish(&[Some(1.)], 2);
        assert_eq!(order(&hits), [0, 1]);
        assert!(hits.iter().all(|h| h.semantic_index.is_none()));
    }

    #[test]
    fn streamed_scores_reject_nonfinite_values_and_allow_small_fp32_roundoff() {
        let scores = [
            Some(f64::NAN),
            Some(f64::INFINITY),
            Some(f64::NEG_INFINITY),
            Some(-1.001),
            Some(1.001),
            Some(-1.0000002),
            Some(1.0000001),
            Some(0.0),
            None,
        ];
        let corpus = (0..9).map(|n| part(n, "", &[])).collect::<Vec<_>>();
        let hits = rank_scored(Method::Semantic, "", &scores, &corpus, 9);
        assert_eq!(order(&hits), [6, 7, 5]);
        assert_eq!(hits[0].similarity, Some(1.0));
        assert_eq!(hits[2].similarity, Some(-1.0));
    }

    #[test]
    fn a_misaligned_score_stream_does_not_apply_even_the_first_score() {
        let corpus = [part(1, "", &[1.0]), part(2, "sleep", &[])];
        let scores = [Some(1.0), None, Some(1.0)];
        for invalid in [&scores[..1], &scores[..]] {
            assert!(rank_scored(Method::Semantic, "", invalid, &corpus, 2).is_empty());
            assert_eq!(
                rank_scored(Method::Hybrid, "sleep", invalid, &corpus, 2),
                rank(Method::Keywords, "sleep", None, &corpus, 2)
            );
        }
    }

    #[test]
    fn direct_identifiers_stay_first_and_collapse_with_other_pages() {
        let corpus = [
            part(1, "control", &[1.0]),
            part(2, "control", &[1.0]),
            Passage {
                direct: true,
                ..part(2, "10.1234/ctrl", &[])
            },
        ];
        for method in [Method::Keywords, Method::Semantic, Method::Hybrid] {
            let search = |count| rank(method, "control", Some(&[1.0]), &corpus, count);
            assert_eq!(order(&search(5)), [2, 0]);
            assert_eq!(order(&search(1)), [2]);
            assert!(search(0).is_empty());
        }
    }
}
