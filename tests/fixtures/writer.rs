//! Synthetic sources and citation sites shared by the document tests and Writer.
mod references;
pub(crate) use self::references::TestResult;
use self::references::fixtures;
use reference_citation::{Cite, RichText, document::Site};
use reference_domain::{CitationKey, Reference, ReferenceId};

pub(crate) fn works() -> TestResult<Vec<Reference>> {
    let mut sources = vec![];
    for (i, sample) in fixtures()?.into_iter().enumerate() {
        sources.push(Reference {
            id: ReferenceId(i64::try_from(i)? + 1),
            bibliography: sample.bibliography(),
            citation_key: CitationKey::new(sample.id).ok_or("invalid key")?,
        });
    }
    // A stale source with the same public metadata but a different identity.
    sources[2].bibliography = sources[0].bibliography.clone();
    Ok(sources)
}

pub(crate) fn site(id: u64, work: i64) -> Site {
    Site {
        id,
        items: vec![Cite {
            id: ReferenceId(work),
            page: None,
        }],
        prefix: String::new(),
        suffix: String::new(),
    }
}

pub(crate) fn plain(runs: &RichText) -> String {
    runs.iter().map(|run| run.text.as_str()).collect()
}
