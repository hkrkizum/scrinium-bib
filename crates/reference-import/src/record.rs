//! Shared import values preserve originals separately from comparison keys.
use reference_application::identifiers;
use reference_domain::{Author, Bibliography, MetadataField, ReferenceKind};
use thiserror::Error;

/// One preview row before allocating a library identity or citation key.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ImportedRecord {
    /// Editable, structured data.
    pub work: Bibliography,
    /// Citation key supplied by the source.
    pub key: Option<String>,
    /// Identifier within the source, independent of any library identity.
    pub source_id: Option<String>,
    /// Untrusted references only. Never opened by the parser.
    pub attachments: Vec<String>,
    /// Original record, including unrecognized fields and internal line endings.
    pub raw: String,
    /// Effective BibTeX string bindings used by this entry, in use order.
    /// Definitions are external to the verbatim text in `raw`.
    pub string_bindings: Vec<(String, String)>,
    /// Review messages without private source data.
    pub warnings: Vec<String>,
}

/// Fatal errors have no embedded input, file paths or document fragments.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum ParseError {
    /// Input must be UTF-8, with or without a byte-order mark.
    #[error("Unsupported encoding or invalid UTF-8")]
    InvalidEncoding,
    /// Cannot safely identify bibliographic record boundaries.
    #[error("Invalid bibliographic data")]
    Malformed,
    /// No records to preview.
    #[error("No records found")]
    Empty,
}

impl ImportedRecord {
    pub(crate) fn new(raw: &str, kind: ReferenceKind) -> Self {
        Self {
            work: Bibliography {
                kind,
                title: String::new(),
                authors: Vec::new(),
                year: None,
                container_title: None,
                doi: None,
                pmid: None,
                abstract_text: None,
                metadata: Vec::new(),
            },
            key: None,
            source_id: None,
            attachments: Vec::new(),
            raw: raw.to_owned(),
            string_bindings: Vec::new(),
            warnings: Vec::new(),
        }
    }

    pub(crate) fn warn(&mut self, warning: &str) {
        if !self.warnings.iter().any(|w| w == warning) {
            self.warnings.push(warning.into());
        }
    }

    pub(crate) fn attribute(&mut self, name: &str, value: &str, author: Option<usize>) {
        self.work.metadata.push(MetadataField {
            name: name.into(),
            value: value.into(),
            author,
        });
    }

    pub(crate) fn field(&mut self, name: &str, value: &str) {
        self.attribute(name, value, None);
    }

    pub(crate) fn unmapped(&mut self, name: &str, value: &str) {
        self.field(name, value);
        self.warn("Unmapped fields retained");
    }

    pub(crate) fn date(&mut self, value: &str) {
        let year = value.get(..4).and_then(|s| s.parse::<i32>().ok());
        if self.work.year.is_none() {
            self.work.year = year;
        }
        if year.is_none() {
            self.warn("Check publication date");
        }
        self.field("publication-date", value);
    }

    pub(crate) fn pmid(&mut self, value: &str) {
        if let Some(first) = &self.work.pmid {
            if identifiers::trimmed(first) != identifiers::trimmed(value) {
                self.field("pmid", value);
                self.warn("Conflicting PMIDs");
            }
        } else {
            self.work.pmid = Some(value.into());
        }
    }

    pub(crate) fn doi(&mut self, value: &str) {
        if let Some(first) = &self.work.doi {
            if identifiers::doi(first) != identifiers::doi(value) {
                self.field("doi", value);
                self.warn("Conflicting DOIs");
            }
        } else {
            self.work.doi = Some(value.into());
        }
    }
}

// Only an explicit comma supplies personal name boundaries.
pub(crate) fn person(value: &str) -> Author {
    let (family, given) = value.split_once(',').unwrap_or((value, ""));
    Author::Person {
        family: family.trim().into(),
        given: given.trim().into(),
    }
}
