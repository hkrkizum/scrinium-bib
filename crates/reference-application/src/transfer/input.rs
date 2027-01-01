//! Parser contract shared by file imports, downloads and original-record checks.
use crate::identifiers;
use reference_domain::{Bibliography, ReferenceKind};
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

impl ImportedRecord {
    /// A source without a usable record number is identified by its exact contents.
    pub fn origin<'a>(&'a self, fingerprint: &'a str) -> &'a str {
        self.source_id
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(fingerprint)
    }

    /// Begin an empty record, preserving its original text.
    pub fn new(raw: &str, kind: ReferenceKind) -> Self {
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
}

/// Parse bytes in the selected format without reading files or writing to a library.
pub type Parse = fn(Format, &[u8]) -> Result<Vec<ImportedRecord>, ParseError>;

/// The decoder selected for a preview. Reuse it on confirmation and retry.
#[derive(Clone, Copy, Debug)]
pub struct Parser {
    /// The format selected by the caller.
    pub format: Format,
    parse: Parse,
}

impl Parser {
    /// Bind a decoder to the selected file format.
    pub fn new(format: Format, parse: Parse) -> Self {
        Self { format, parse }
    }

    /// Decode without granting attachment access to downloaded records.
    pub fn records(self, bytes: &[u8]) -> Result<Vec<ImportedRecord>, ParseError> {
        (self.parse)(self.format, bytes)
    }

    /// Downloaded records may only identify themselves by the requested DOI or PMID.
    /// Ignore vendor-specific IDs and never open locations supplied by a provider.
    pub fn restrict_download(self, records: &mut [ImportedRecord]) -> Option<()> {
        let [record] = records else {
            return None;
        };
        let id = match self.format {
            Format::Ris => identifiers::doi(record.work.doi.as_deref()?),
            Format::Nbib => record.work.pmid.clone()?,
            _ => return None,
        };
        if id.is_empty() {
            return None;
        }
        record.source_id = Some(id);
        record.attachments.clear();
        Some(())
    }
}
