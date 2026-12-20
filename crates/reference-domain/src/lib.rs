//! Domain rules shared by the desktop and CLI, independent of GUI, COM and storage.

/// A permanent identifier within one library, independent of citation keys.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct ReferenceId(pub i64);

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

/// The kind of work being cited.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReferenceKind {
    /// An article in a journal.
    JournalArticle,
    /// A whole book.
    Book,
    /// A chapter in a book.
    Chapter,
    /// A published report.
    Report,
    /// A work outside the other publication types.
    Other,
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
