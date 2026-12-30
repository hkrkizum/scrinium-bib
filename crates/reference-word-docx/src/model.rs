//! Shared manuscript data and failures, independent of the package and format readers.
/// Failures are deliberately free of manuscript contents and paths.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Could not read or write a file.
    #[error("Document I/O failure")]
    Io,
    /// Missing, duplicate or malformed package data.
    #[error("Invalid document structure")]
    Invalid,
    /// Unsafe edit context, unsupported field or unexpected content.
    #[error("Unsupported document or field structure")]
    Unsupported,
    /// An unmanaged citation or another citation engine was detected.
    #[error("References from another citation manager")]
    Foreign,
    /// Citation without an unambiguous matching source.
    #[error("Missing or ambiguous Word source")]
    Unresolved,
    /// Locked display, code or source no longer matches its saved version.
    #[error("Manually changed Word field or source")]
    Edited,
    /// Resource limit reached.
    #[error("Document exceeds processing limits")]
    TooLarge,
    /// Output already exists or is not a matching destination.
    #[error("A new destination with the original file type is required")]
    Destination,
    /// The file changed after it was opened.
    #[error("Source document changed during review")]
    Changed,
}

pub(crate) type Result<T> = std::result::Result<T, Error>;

/// A citation or bibliography in the main story.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Field {
    /// Original complete instruction, including switches.
    pub code: String,
    /// Document-local source tags in citation order. Empty for a bibliography.
    pub tags: Vec<String>,
    /// Plain display, with line breaks between bibliography entries.
    pub text: String,
    /// Word's field lock, independent of the document protection state.
    pub locked: bool,
}

/// Inspection is also available for documents with unresolved references.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Inventory {
    /// Every citation in document order, retaining repeated works.
    pub citations: Vec<Field>,
    /// The one existing Word bibliography, if present.
    pub bibliography: Option<Field>,
    /// Standalone source XML including the inherited bibliography namespace.
    pub sources: Vec<String>,
    /// Application-owned public snapshot for reformatting on another computer.
    pub state: Option<String>,
    /// Draft-only per-work locators keyed by zero-based citation position.
    /// Word fields cannot represent multiple pages per group or a chapter/section label.
    pub group_pages: std::collections::BTreeMap<usize, Vec<String>>,
}

/// One text span in a preformatted CSL result.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Run {
    /// Plain text, never interpreted as XML or a Word field code.
    pub text: String,
    /// Italic text.
    pub italic: bool,
    /// Bold text.
    pub bold: bool,
    /// Raised text.
    pub superscript: bool,
    /// Lowered text.
    pub subscript: bool,
}

/// Fully formatted output in the same order as the inspected document.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Rendered {
    /// One group of runs per citation, including repeated works.
    pub citations: Vec<Vec<Run>>,
    /// One group of runs per bibliography entry.
    pub bibliography: Vec<Vec<Run>>,
}
