//! Compare bibliographic identifiers without importing a storage or Unicode adapter.
use crate::Bibliography;

/// Primary comparison keys plus conflicts with secondary metadata.
#[derive(Debug, PartialEq, Eq)]
pub struct Identity {
    /// Resolver-free DOI comparison key.
    pub doi: String,
    /// PMID comparison key with significant leading zeros.
    pub pmid: String,
    /// A retained extra identifier disagrees with its primary.
    pub contradictory: bool,
}

impl Identity {
    /// Use the same normalizers for primary and secondary identifiers.
    pub fn of(work: &Bibliography, doi: fn(&str) -> String, pmid: fn(&str) -> String) -> Self {
        let primary_doi = doi(work.doi.as_deref().unwrap_or_default());
        let primary_pmid = pmid(work.pmid.as_deref().unwrap_or_default());
        let contradictory = work.metadata.iter().any(|field| match field.name.as_str() {
            "doi" => doi(&field.value) != primary_doi,
            "pmid" => pmid(&field.value) != primary_pmid,
            _ => false,
        });
        Self {
            doi: primary_doi,
            pmid: primary_pmid,
            contradictory,
        }
    }

    /// Two known primary identifiers disagree.
    pub fn disagrees(&self, other: &Self) -> bool {
        let different = |a: &str, b: &str| !a.is_empty() && !b.is_empty() && a != b;
        different(&self.doi, &other.doi) || different(&self.pmid, &other.pmid)
    }

    /// A mismatch within either record or across the pair requires review.
    pub fn conflicts(&self, other: &Self) -> bool {
        self.contradictory || other.contradictory || self.disagrees(other)
    }
}
