//! Frozen manuscript data. Database snapshots and comparison belong to the reader.
use super::views::Origin;
use serde::{Deserialize, Serialize};

/// Includes repeated citations. This is also the upper bound for a single site.
pub(crate) const MAX_WORKS: usize = 1000;

/// Pin the order, locators and style revision without copying library records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Paper {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) identity: Option<String>,
    pub(crate) entries: Vec<Entry>,
    pub(crate) style: String,
    pub(crate) revision: String,
    pub(crate) locale: String,
    pub(crate) origin: Option<Origin>,
}

/// The row locates a candidate. Its public ID protects the saved locator.
/// Older snapshots retain their registration spelling until reviewed and saved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) id: i64,
    pub(crate) key: String,
    pub(crate) page: String,
    /// Absent on older manuscripts: all citations belong to one group.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) new_site: bool,
    pub(crate) fingerprint: String,
}

#[cfg(test)]
/// A valid library setting with no live source or identifying data.
pub(crate) fn sample_paper() -> Paper {
    Paper {
        identity: None,
        entries: vec![Entry {
            id: 1,
            key: "example".into(),
            page: "145".into(),
            new_site: false,
            fingerprint: "1".repeat(64),
        }],
        style: "http://www.zotero.org/styles/apa".into(),
        revision: "a".repeat(64),
        locale: "en-US".into(),
        origin: None,
    }
}
