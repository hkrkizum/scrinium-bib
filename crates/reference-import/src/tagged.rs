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
    let ris = first == "TY";
    let delimiter = if input.contains('\n') { '\n' } else { '\r' };
    for raw in input.split_inclusive(delimiter) {
        let line = raw.trim_end();
        let pair = line
            .split_once('-')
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
