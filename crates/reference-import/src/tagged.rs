//! Preserve a byte-exact record alongside its unfolded, ordered fields.

use crate::{ImportedRecord, ParseError};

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
    for raw in input.split_inclusive('\n') {
        let line = raw.trim_end();
        if line.is_empty() {
            if !fields.is_empty() {
                rows.push(convert(&input[start..offset], std::mem::take(&mut fields)));
            }
        } else if line.starts_with(char::is_whitespace) {
            let (_, value) = fields.last_mut().ok_or(ParseError::Malformed)?;
            value.push(' ');
            value.push_str(line.trim_start());
        } else {
            let (name, value) = line.split_once('-').ok_or(ParseError::Malformed)?;
            let tag = name.trim_end();
            if tag.is_empty() || tag.len() > 4 || !tag.bytes().all(|b| b.is_ascii_alphanumeric()) {
                return Err(ParseError::Malformed);
            }
            if tag == first && !fields.is_empty() {
                rows.push(convert(&input[start..offset], std::mem::take(&mut fields)));
            }
            if fields.is_empty() {
                if tag != first {
                    return Err(ParseError::Malformed);
                }
                start = offset;
            }
            fields.push((tag, value.trim_start().into()));
        }
        offset += raw.len();
    }
    if !fields.is_empty() {
        rows.push(convert(&input[start..], fields));
    }
    Ok(rows)
}
