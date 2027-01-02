//! Domain rules shared by the desktop and CLI, independent of GUI, COM and storage.

pub mod analysis;
pub mod appraisal;
pub mod attachment;
pub mod backup;
pub mod citation_sites;
pub mod discovery;
pub mod field;
pub mod retention;

/// Default number of references requested in a paginated view.
pub const DEFAULT_PAGE_SIZE: u32 = 50;
pub mod identity;
mod kind;
pub mod pdf_text;
pub mod project;
pub mod public_link;
pub mod reconcile;
pub mod relations;
pub mod research;
pub mod review;
pub mod selection;
pub mod transfer;
pub mod worksheet;

pub use crate::kind::{ReferenceKind, field_name_ja, metadata_keys};

/// A permanent identifier within one library, independent of citation keys.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ReferenceId(pub i64);

/// Issues receipts for one open catalog. Keep the issuer inside the repository.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrashSession(u64);

impl Default for TrashSession {
    fn default() -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        // Only lives in memory. No receipt can cross a process restart.
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self(NEXT.fetch_add(1, Ordering::Relaxed))
    }
}

impl TrashSession {
    /// Bind the two identities read in the same snapshot to this session.
    pub fn issue(self, work_id: ReferenceId, id: i64) -> TrashEntry {
        TrashEntry {
            work_id,
            id,
            session: self,
        }
    }

    /// Reject foreign receipts even when both row numbers happen to match.
    pub fn owns(self, entry: TrashEntry) -> bool {
        self == entry.session
    }
}

/// Immutable receipt for one particular move of a work to the trash.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TrashEntry {
    work_id: ReferenceId,
    id: i64,
    session: TrashSession,
}

impl TrashEntry {
    /// Permanent identity of the work within its library.
    pub fn work_id(self) -> ReferenceId {
        self.work_id
    }

    /// Number renewed if the work is restored and trashed again.
    pub fn id(self) -> i64 {
        self.id
    }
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

impl Label {
    /// Ignore surrounding spaces, but never accept a control character in a supplied label.
    pub fn checked_name(name: &str) -> Option<&str> {
        let trimmed = name.trim();
        (!trimmed.is_empty() && !name.chars().any(char::is_control)).then_some(trimmed)
    }
}

/// Local registration spelling and, after persistence, independent public identity.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CitationKey {
    local: String,
    public: Option<String>,
    label: Option<String>,
}

impl CitationKey {
    /// Preserve the exact spelling. Empty keys, spaces and controls are invalid.
    pub fn new(key: impl Into<String>) -> Option<Self> {
        let key = key.into();
        if key.is_empty() || key.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return None;
        }
        Some(Self {
            local: key,
            public: None,
            label: None,
        })
    }

    /// Exact spelling of the local key, including imported keys.
    pub fn as_str(&self) -> &str {
        &self.local
    }

    /// Labels are local display hints. An explicit empty string means ID only.
    pub fn with_label(mut self, label: Option<String>) -> Self {
        self.label = label.filter(|value| value != &self.local);
        self
    }

    /// Default to the spelling captured at registration.
    pub fn label(&self) -> &str {
        self.label.as_deref().unwrap_or(self.as_str())
    }

    /// Bind the token read alongside this record from the library.
    pub fn with_token(mut self, token: [u8; 16]) -> Self {
        self.public = Some(citation_id(token));
        self
    }

    /// The persistent external identifier, absent on standalone sample records.
    pub fn public_id(&self) -> Option<&str> {
        self.public.as_deref()
    }

    /// External key for publication. Standalone records may already be keyed.
    pub fn publication(&self) -> &str {
        self.public_id().unwrap_or(self.as_str())
    }
}

const BASE32: &[u8; 32] = b"abcdefghijklmnopqrstuvwxyz234567";

/// Lossless lowercase RFC 4648 encoding with a letter prefix, no padding.
pub fn citation_id(token: [u8; 16]) -> String {
    let mut text = String::with_capacity(27);
    text.push('r');
    let mut buffer = 0u16;
    let mut bits = 0;
    for byte in token {
        buffer = (buffer << 8) | u16::from(byte);
        bits += 8;
        while bits >= 5 {
            bits -= 5;
            text.push(char::from(BASE32[usize::from((buffer >> bits) & 31)]));
        }
    }
    text.push(char::from(BASE32[usize::from((buffer << (5 - bits)) & 31)]));
    text
}

/// Decode only the canonical full ID. Reject alternate final padding bits.
pub fn citation_token(text: &str) -> Option<[u8; 16]> {
    if text.len() != 27 {
        return None;
    }
    let mut token = [0; 16];
    let mut bits = 0;
    let mut buffer = 0u16;
    let mut output = token.iter_mut();
    for byte in text.strip_prefix('r')?.bytes() {
        let digit = match byte {
            b'a'..=b'z' => byte - b'a',
            b'2'..=b'7' => byte - b'2' + 26,
            _ => return None,
        };
        buffer = (buffer << 5) | u16::from(digit);
        bits += 5;
        if bits >= 8 {
            bits -= 8;
            *output.next()? = (buffer >> bits) as u8;
        }
    }
    (buffer & 3 == 0).then_some(token)
}

/// Empty suppresses a hint. Other labels must fit a single line.
pub fn valid_citation_label(label: &str) -> bool {
    label.is_empty()
        || (label.len() <= 512 && !label.trim().is_empty() && !label.chars().any(char::is_control))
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

/// A persisted work must have at least one non-whitespace title character.
pub fn valid_title(title: &str) -> bool {
    !title.trim().is_empty()
}

impl Bibliography {
    /// Every committed work needs a nonempty title. Drafts may be incomplete.
    pub fn has_title(&self) -> bool {
        valid_title(&self.title)
    }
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

#[cfg(test)]
mod identity_tests {
    use super::*;

    #[test]
    fn public_ids_match_the_quarto_probe_and_require_canonical_padding() {
        let token = 0x910efe6ade204d73a416fe772176e50bu128.to_be_bytes();
        let id = "rsehp42w6ebgxhjaw7z3sc5xfbm";
        assert_eq!(citation_id(token), id);
        for bytes in [token, [0xff; 16], [0; 16]] {
            assert_eq!(citation_token(&citation_id(bytes)), Some(bytes));
        }
        assert_eq!(citation_token("rsehp42w6ebgxhjaw7z3sc5xfbn"), None);
        assert_eq!(citation_token(&id.to_uppercase()), None);
        assert_eq!(citation_token(&id[1..]), None);
    }
}
