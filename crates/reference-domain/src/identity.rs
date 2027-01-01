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

    /// At least one nonempty primary identifier agrees.
    pub fn shares_identifier(&self, other: &Self) -> bool {
        (!self.doi.is_empty() && self.doi == other.doi)
            || (!self.pmid.is_empty() && self.pmid == other.pmid)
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

/// Independent matching signals, including contradictory known identifiers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Evidence {
    /// Matching normalized digital object identifiers.
    pub doi: bool,
    /// Matching nonempty PubMed identifiers.
    pub pmid: bool,
    /// Same normalized title and known year.
    pub title_year: bool,
    /// A known pair of identifiers disagrees. Consolidation is not allowed.
    pub conflict: bool,
}

impl Evidence {
    /// A disagreement remains visible for review even when the match cannot be merged.
    pub fn proposed(self) -> bool {
        self.doi || self.pmid || self.title_year
    }

    /// Without a matching signal and compatible identifiers, never consolidate a pair.
    pub fn mergeable(self) -> bool {
        self.proposed() && !self.conflict
    }

    /// Compare normalized identifiers and the supplied title normalization.
    pub fn compare(
        a: &Bibliography,
        b: &Bibliography,
        left: &Identity,
        right: &Identity,
        normalized: fn(&str) -> String,
    ) -> Self {
        Self {
            doi: !left.doi.is_empty() && left.doi == right.doi,
            pmid: !left.pmid.is_empty() && left.pmid == right.pmid,
            title_year: a.year.is_some()
                && a.year == b.year
                && !a.title.trim().is_empty()
                && normalized(&a.title) == normalized(&b.title),
            conflict: left.conflicts(right),
        }
    }
}
