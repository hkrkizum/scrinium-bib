//! Read the exact documents displayed by the caller. Never infer a graph
//! edge from a feature vector, or mix lexical and trained representations.
use super::{brief, cached_features};
use reference_domain::{
    ReferenceId,
    analysis::{self, Label, Point},
    relations::{self, Candidates, Network},
};
use reference_storage::SqliteStore;
use std::{collections::HashMap, path::Path};

pub(crate) enum Job {
    Graph(Vec<(ReferenceId, ReferenceId, String)>),
    Plot { labels: Vec<Label>, groups: usize },
    Pairs,
}

pub(crate) enum Space {
    Lexical,
    Model(String),
    Incomplete,
}

pub(crate) enum Output {
    Graph(Network),
    Plot {
        space: Space,
        points: Vec<Point>,
    },
    Pairs {
        space: Space,
        candidates: Candidates,
        identifiers: HashMap<ReferenceId, String>,
    },
}

pub(crate) fn compute(
    path: &Path,
    ids: &[ReferenceId],
    job: Job,
    lexical: bool,
) -> Result<Output, String> {
    let papers = SqliteStore::read_selection(path, ids).map_err(|e| e.to_string())?;
    if let Job::Graph(links) = job {
        return Ok(Output::Graph(relations::network(&papers, &links)));
    }
    let cached = if lexical {
        Ok(None)
    } else {
        cached_features(path, &papers)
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
            (source, analysis::tfidf(&texts))
        }
    };
    if let Job::Plot { labels, groups } = job {
        let points = analysis::analyze(&rows, &labels, groups).ok_or("Invalid analysis input")?;
        Ok(Output::Plot { space, points })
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
