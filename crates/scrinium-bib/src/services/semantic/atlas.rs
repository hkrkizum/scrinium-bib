//! Read the exact documents displayed by the caller. Never infer a graph
//! edge from a feature vector, or mix lexical and trained representations.
use super::{brief, index::cached_features_while};
use reference_domain::{
    ReferenceId,
    analysis::{self, Label, Point},
    relations::{self, Candidates, Network},
};
use reference_storage::SqliteStore;
use std::{collections::HashMap, path::Path};

#[derive(PartialEq, Eq)]
pub(crate) enum Job {
    Graph(Vec<(ReferenceId, ReferenceId, String)>),
    Plot { labels: Vec<Label>, groups: usize },
    Pairs,
}

#[derive(Clone)]
pub(crate) enum Space {
    Lexical,
    Model(String),
    Incomplete,
}

pub(crate) enum Output {
    Graph(Network),
    Plot {
        space: Space,
        points: std::sync::Arc<[Point]>,
    },
    Pairs {
        space: Space,
        candidates: Candidates,
        identifiers: HashMap<ReferenceId, String>,
    },
}

#[cfg(test)]
pub(crate) fn compute(
    path: &Path,
    ids: &[ReferenceId],
    job: Job,
    lexical: bool,
) -> Result<Output, String> {
    compute_while(path, ids, &job, lexical, &|| false)
}

pub(crate) fn compute_while(
    path: &Path,
    ids: &[ReferenceId],
    job: &Job,
    lexical: bool,
    stopped: &dyn Fn() -> bool,
) -> Result<Output, String> {
    let reader = SqliteStore::reader(path).map_err(|e| e.to_string())?;
    let mut papers = Vec::with_capacity(ids.len());
    for block in ids.chunks(reference_storage::vectors::BATCH_LIMIT) {
        if stopped() {
            return Err("Stopped".into());
        }
        papers.extend(
            reader
                .selected_references(block)
                .map_err(|e| e.to_string())?,
        );
    }
    if let Job::Graph(links) = job {
        return Ok(Output::Graph(relations::network(&papers, links)));
    }
    let cached = if lexical {
        Ok(None)
    } else {
        cached_features_while(path, &papers, stopped)
    };
    let (space, rows) = match cached {
        Ok(Some(features)) => (Space::Model(features.label), features.rows),
        result => {
            let texts = papers.iter().map(brief).collect::<Vec<_>>();
            let source = if result.is_err() {
                Space::Incomplete
            } else {
                Space::Lexical
            };
            (
                source,
                analysis::tfidf_while(&texts, stopped).ok_or("Stopped")?,
            )
        }
    };
    if let Job::Plot { labels, groups } = job {
        let points = analysis::analyze_while(&rows, labels, *groups, stopped)
            .ok_or("Invalid analysis input")?;
        Ok(Output::Plot {
            space,
            points: points.into(),
        })
    } else {
        let candidates = reference_application::identifiers::duplicates(&papers, Some(&rows));
        let identifiers = papers
            .iter()
            .map(|p| {
                let b = &p.bibliography;
                (
                    p.id,
                    format!(
                        "DOI {}    PMID {}",
                        b.doi.as_deref().unwrap_or("-"),
                        b.pmid.as_deref().unwrap_or("-")
                    ),
                )
            })
            .collect();
        Ok(Output::Pairs {
            space,
            candidates,
            identifiers,
        })
    }
}
