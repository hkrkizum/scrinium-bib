//! Parse bibliographic exports without touching the library or opening attachments.

mod bibtex;
mod endnote;
mod nbib;
mod ris;
mod tagged;

use reference_domain::{Author, Bibliography, MetadataField, ReferenceKind};
use thiserror::Error;

/// User-selected input format. Extensions alone do not identify an export.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Format {
    /// PubMed text records.
    Nbib,
    /// Research Information Systems tagged records.
    Ris,
    /// EndNote XML export.
    EndNoteXml,
    /// BibTeX entries.
    BibTex,
}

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

/// Read records in file order. Missing titles stay blank for per-record review.
pub fn parse(format: Format, bytes: &[u8]) -> Result<Vec<ImportedRecord>, ParseError> {
    let text = std::str::from_utf8(bytes).map_err(|_| ParseError::InvalidEncoding)?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if text.trim().is_empty() {
        return Err(ParseError::Empty);
    }
    if text.contains('\0') {
        return Err(ParseError::Malformed);
    }
    let mut rows = match format {
        Format::Nbib => tagged::parse(text, "PMID", nbib::record)?,
        Format::Ris => tagged::parse(text, "TY", ris::record)?,
        Format::EndNoteXml => endnote::parse(text)?,
        Format::BibTex => bibtex::parse(text)?,
    };
    if rows.is_empty() {
        return Err(ParseError::Empty);
    }
    for row in &mut rows {
        if row.work.title.trim().is_empty() {
            row.warn("Missing title");
        }
    }
    Ok(rows)
}

impl ImportedRecord {
    fn new(raw: &str, kind: ReferenceKind) -> Self {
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

    fn warn(&mut self, warning: &str) {
        if !self.warnings.iter().any(|w| w == warning) {
            self.warnings.push(warning.into());
        }
    }

    fn attribute(&mut self, name: &str, value: &str, author: Option<usize>) {
        self.work.metadata.push(MetadataField {
            name: name.into(),
            value: value.into(),
            author,
        });
    }

    fn field(&mut self, name: &str, value: &str) {
        self.attribute(name, value, None);
    }

    fn unmapped(&mut self, name: &str, value: &str) {
        self.field(name, value);
        self.warn("Unmapped fields retained");
    }

    fn date(&mut self, value: &str) {
        let year = value.get(..4).and_then(|s| s.parse::<i32>().ok());
        if self.work.year.is_none() {
            self.work.year = year;
        }
        if year.is_none() {
            self.warn("Check publication date");
        }
        self.field("publication-date", value);
    }

    fn pmid(&mut self, value: &str) {
        if let Some(first) = &self.work.pmid {
            if first != value {
                self.field("pmid", value);
                self.warn("Conflicting PMIDs");
            }
        } else {
            self.work.pmid = Some(value.into());
        }
    }

    fn doi(&mut self, value: &str) {
        if let Some(first) = &self.work.doi {
            if !first.eq_ignore_ascii_case(value) {
                self.field("doi", value);
                self.warn("Conflicting DOIs");
            }
        } else {
            self.work.doi = Some(value.into());
        }
    }
}

// Only an explicit comma supplies personal name boundaries.
fn person(value: &str) -> Author {
    let (family, given) = value.split_once(',').unwrap_or((value, ""));
    Author::Person {
        family: family.trim().into(),
        given: given.trim().into(),
    }
}
