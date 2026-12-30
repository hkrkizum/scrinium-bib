//! Preserve a byte-exact record alongside its unfolded, ordered fields.

use crate::record::{ImportedRecord, ParseError};

pub(super) type Fields<'a> = Vec<(&'a str, String)>;

pub(super) fn parse(
    input: &str,
    first: &str,
    convert: fn(&str, Fields<'_>) -> ImportedRecord,
) -> Result<Vec<ImportedRecord>, ParseError> {
    let mut rows = Vec::new();
    let mut fields = Fields::new();
    let mut start = 0;
    let mut offset = 0;
    let ris = first == "TY";
    // Some exporters omit both spaces around the dash. Infer that dialect
    // only from the record header. In standard RIS, IL-6 and ER-positive
    // at the start of a wrapped abstract are ordinary text.
    let mut compact = false;
    let delimiter = if input.contains('\n') { '\n' } else { '\r' };
    for raw in input.split_inclusive(delimiter) {
        let line = raw.trim_end();
        if ris && fields.is_empty() {
            compact = line.starts_with("TY-");
        }
        let pair = line
            .split_once('-')
            .filter(|(name, value)| {
                !ris || compact
                    || name.ends_with(char::is_whitespace)
                    || value.is_empty()
                    || value.starts_with(char::is_whitespace)
            })
            .map(|(name, v)| (name.trim_end(), v.trim_start()))
            .filter(|(tag, _)| {
                !tag.is_empty()
                    && (if ris { tag.len() == 2 } else { tag.len() <= 4 })
                    && tag.bytes().all(|b| b.is_ascii_alphanumeric())
            });
        if line.is_empty() {
            if !ris && !fields.is_empty() {
                rows.push(convert(&input[start..offset], std::mem::take(&mut fields)));
            }
        } else if let Some((tag, value)) = pair {
            if tag == first && !fields.is_empty() {
                rows.push(convert(&input[start..offset], std::mem::take(&mut fields)));
            }
            if fields.is_empty() {
                if tag != first {
                    return Err(ParseError::Malformed);
                }
                start = offset;
            }
            fields.push((tag, value.into()));
            if ris && tag == "ER" {
                rows.push(convert(
                    &input[start..offset + raw.len()],
                    std::mem::take(&mut fields),
                ));
            }
        } else if ris || line.starts_with(char::is_whitespace) {
            let (_, value) = fields.last_mut().ok_or(ParseError::Malformed)?;
            value.push(' ');
            value.push_str(line.trim_start());
        } else {
            return Err(ParseError::Malformed);
        }
        offset += raw.len();
    }
    if !fields.is_empty() {
        rows.push(convert(&input[start..], fields));
    }
    Ok(rows)
}
