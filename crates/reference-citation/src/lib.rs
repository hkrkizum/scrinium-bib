//! Offline CSL citation rendering and local style management.
use reference_domain::ReferenceId;
use thiserror::Error;

pub mod catalog;
pub mod document;
pub mod editor;
pub mod engine;
pub mod layout;
pub mod mapping;
pub mod output;
pub mod public;
pub mod quarto;
pub mod similarity;
pub mod validation;

/// Style files included with the application, independent styles followed by aliases.
pub const BUILTINS: &[&str] = &[
    include_str!("../assets/nlm-citation-sequence.csl"),
    include_str!("../assets/apa.csl"),
    include_str!("../assets/american-medical-association.csl"),
    include_str!("../assets/nature.csl"),
    include_str!("../assets/sist02.csl"),
    include_str!("../assets/elsevier-with-titles.csl"),
    include_str!("../assets/vancouver-nlm.csl"),
];

/// Localized terms for the supported styles, available without a network.
pub const LOCALES: &[(&str, &str)] = &[
    ("en-US", include_str!("../assets/locales-en-US.xml")),
    ("en-GB", include_str!("../assets/locales-en-GB.xml")),
    ("ja-JP", include_str!("../assets/locales-ja-JP.xml")),
];

/// Errors which prevent producing a safe, complete result.
#[derive(Debug, Error)]
pub enum Error {
    /// Invalid input or unsupported style.
    #[error("{0}")]
    Invalid(String),
    /// The selected resource could not be read or written.
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// A citation operation result.
pub type Result<T> = std::result::Result<T, Error>;

/// A single citation occurrence. A page locator is local to this occurrence.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cite {
    /// Stable library identity.
    pub id: ReferenceId,
    /// Optional pages or a labeled chapter (chap. 3) or section (sec. 2.1).
    pub page: Option<String>,
}

/// An output diagnostic linked to the source work.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Warning {
    /// Work to review.
    pub id: ReferenceId,
    /// Diagnostic for this work.
    pub message: String,
}

/// Rendered citations and references from one formatting session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Rendered {
    /// Final text for each citation cluster, in input order.
    pub citations: Vec<RichText>,
    /// Unique works in bibliography order, including labels.
    pub bibliography: Vec<RichText>,
    /// Source IDs in exactly the same order as the rendered bibliography.
    pub bibliography_ids: Vec<ReferenceId>,
    /// Metadata or formatting issues to review.
    pub warnings: Vec<Warning>,
    /// Whether to indent continuation lines.
    pub hanging_indent: bool,
}

/// Text runs, in output order.
pub type RichText = Vec<Run>;

/// A text span with semantic emphasis, never raw markup.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    /// Verbatim plain text.
    pub text: String,
    /// Italic emphasis.
    pub italic: bool,
    /// Strong emphasis.
    pub bold: bool,
    /// Raised characters.
    pub superscript: bool,
    /// Lowered characters.
    pub subscript: bool,
    /// Optional link target.
    pub url: Option<String>,
}
