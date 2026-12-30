//! Metadata and revision history shared by the catalog, XML reader and file store.
use crate::Error;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(super) fn invalid(message: impl Into<String>) -> Error {
    Error::Invalid(message.into())
}

pub(super) fn digest(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|v| format!("{v:02x}"))
        .collect()
}

/// Searchable metadata. Child styles inherit missing formatting metadata from
/// their independent parent, but retain their own identity and revision.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StyleInfo {
    /// Stable CSL identifier. Never interpreted as a path or fetched.
    pub id: String,
    /// Style or journal title.
    pub title: String,
    /// Alternative short title.
    pub short: Option<String>,
    /// Declared citation category, such as numeric or author-date.
    pub format: Option<String>,
    /// Subject categories.
    pub fields: Vec<String>,
    /// ISSN, eISSN and linking identifiers.
    pub issn: Vec<String>,
    /// Independent parent required by this style.
    pub parent: Option<String>,
    /// Effective default locale if specified.
    pub locale: Option<String>,
    /// Timestamp reported by the style.
    pub updated: Option<String>,
    /// Digest of the original, unmodified XML.
    pub revision: String,
    /// Whether this style ships read-only with the application.
    pub builtin: bool,
}

impl StyleInfo {
    /// Search names, IDs, subject categories and ISSNs, ignoring case and
    /// optional hyphens in serial numbers.
    pub fn matches(&self, text: &str) -> bool {
        let query = text.trim().to_lowercase();
        if [
            Some(&self.id),
            Some(&self.title),
            self.short.as_ref(),
            self.parent.as_ref(),
        ]
        .into_iter()
        .flatten()
        .chain(&self.fields)
        .any(|field| field.to_lowercase().contains(&query))
        {
            return true;
        }
        let serial = query.replace(['-', ' '], "");
        !serial.is_empty()
            && self.issn.iter().any(|value| {
                value
                    .to_lowercase()
                    .replace(['-', ' '], "")
                    .contains(&serial)
            })
    }
}

/// Renderable local style for a pinned selection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Resolved {
    /// Metadata of the selected style, including its own ID.
    pub info: StyleInfo,
    /// Independent XML with the child locale applied when present.
    pub xml: String,
    /// Effective revision, also tracking changes to the parent.
    pub revision: String,
}

pub(super) type Objects = BTreeMap<String, String>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Index {
    pub(super) version: u8,
    pub(super) generation: u64,
    // Each list is newest first. The head is the current revision.
    pub(super) revisions: BTreeMap<String, Vec<StyleInfo>>,
}

impl Default for Index {
    fn default() -> Self {
        Self {
            version: 1,
            generation: 0,
            revisions: BTreeMap::new(),
        }
    }
}
