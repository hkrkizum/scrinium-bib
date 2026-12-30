//! Domain rules shared by the desktop and CLI, independent of GUI, COM and storage.

pub mod citation_sites;
mod kind;
pub mod public_link;
/// Compare and combine bibliographies while preserving field and author identities.
pub mod reconcile;

pub use crate::kind::{ReferenceKind, field_name_ja, metadata_keys};

/// A permanent identifier within one library, independent of citation keys.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ReferenceId(pub i64);

/// Identifies one particular move of a work to the trash.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrashEntry {
    /// Permanent library identity of the work.
    pub work_id: ReferenceId,
    /// Unique receipt, renewed if the work is restored and trashed again.
    pub id: i64,
}

/// A stable identifier shared by all members of a tag or collection.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct LabelId(pub i64);

/// Tags and collections have independent namespaces.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum LabelKind {
    /// A named collection of works.
    Collection,
    /// A descriptive tag.
    Tag,
}

/// A library-wide classification independent of any one work.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Label {
    /// Memberships use this identifier even after a rename.
    pub id: LabelId,
    /// Distinguishes collections from tags.
    pub kind: LabelKind,
    /// Display name, unique within the kind.
    pub name: String,
}

/// The external identifier used by manuscripts.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CitationKey(String);

impl CitationKey {
    /// Preserve the exact spelling. Empty keys, spaces and controls are invalid.
    pub fn new(key: impl Into<String>) -> Option<Self> {
        let key = key.into();
        if key.is_empty() || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        Some(Self(key))
    }

    /// The exact spelling used for citations.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Whether the key can be pasted literally in a bracketed Q2 citation.
/// Consecutive or trailing punctuation can truncate a bare citation. Quarto
/// also reserves prefixes such as "fig-" for its own cross-references.
pub fn valid_quarto_key(key: &str) -> bool {
    const RESERVED: &[&str] = &[
        "fig", "tbl", "lst", "sec", "eq", "nte", "wrn", "cau", "tip", "imp", "prf", "rem", "sol",
        "thm", "lem", "cor", "prp", "cnj", "def", "exm", "exr", "alg",
    ];
    if let Some((prefix, _)) = key.split_once('-')
        && RESERVED.iter().any(|p| prefix.eq_ignore_ascii_case(p))
    {
        return false;
    }
    let mut word = false;
    for ch in key.chars() {
        if ch.is_ascii_alphanumeric() || ch == '_' {
            word = true;
        } else if word && ":.#$%&-+?<>~/".contains(ch) {
            word = false;
        } else {
            return false;
        }
    }
    word
}

/// A spelling shared by bare Quarto citations, both Bib dialects and
/// manuscript placeholders. Keep the literal spelling of existing keys in
/// the library even when an output-only alias is needed.
pub fn portable_citation_key(key: &str) -> bool {
    valid_quarto_key(key) && !key.contains(['#', '%', '$', '&', '~'])
}

/// A single occurrence of a bibliographic field in source order.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MetadataField {
    /// Standard key or the unchanged source field name.
    pub name: String,
    /// Original spelling with whitespace and punctuation preserved.
    pub value: String,
    /// Zero-based author position, or None for a work-level field.
    pub author: Option<usize>,
}

/// An author as supplied, without inferring name boundaries.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Author {
    /// A personal name with explicit components.
    Person {
        /// Family name.
        family: String,
        /// Given name.
        given: String,
    },
    /// A single literal group name.
    Organization(String),
}

/// Original descriptive fields, independent of library identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Bibliography {
    /// Publication type.
    pub kind: ReferenceKind,
    /// Original title, including punctuation and case.
    pub title: String,
    /// Authors in publication order.
    pub authors: Vec<Author>,
    /// Publication year, if known.
    pub year: Option<i32>,
    /// Journal or other containing publication.
    pub container_title: Option<String>,
    /// Digital object identifier, if supplied.
    pub doi: Option<String>,
    /// PubMed identifier in its original spelling.
    pub pmid: Option<String>,
    /// Original abstract, including any line breaks.
    pub abstract_text: Option<String>,
    /// Additional fields in order, including repeated values.
    pub metadata: Vec<MetadataField>,
}

/// A saved work with its library identity and citation key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Reference {
    /// Identity assigned at registration.
    pub id: ReferenceId,
    /// Stable external key.
    pub citation_key: CitationKey,
    /// Descriptive fields for this work.
    pub bibliography: Bibliography,
}
