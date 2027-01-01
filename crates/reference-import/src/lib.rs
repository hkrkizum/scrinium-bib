//! Parse bibliographic exports without touching the library or opening attachments.

mod bibtex;
mod endnote;
mod nbib;
mod record;
mod ris;
mod tagged;

use crate::record::{FieldsExt, Parser};
pub use crate::record::{Format, ImportedRecord, ParseError};

/// Supply the decoder for a preview and its later confirmation.
pub fn parser(format: Format) -> Parser {
    Parser::new(format, parse)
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
