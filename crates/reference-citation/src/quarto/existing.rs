//! Adopted Quarto bibliographies. Inspect record boundaries and citation
//! keys only. Never deserialize and reserialize fields owned by the author.

mod bib;
#[cfg(test)]
mod tests;

use super::{Format, valid_key};
use crate::{Error, Result};
use serde::{
    Deserialize,
    de::{self, Error as _},
};
use std::collections::HashSet;

/// Upper bound on both the source and the combined UTF-8 bibliography.
pub const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_RECORDS: usize = 65_536;

fn invalid() -> Error {
    Error::Invalid("Invalid or ambiguous existing bibliography".into())
}

fn bounded(len: usize) -> Result<()> {
    (len <= MAX_BYTES).then_some(()).ok_or_else(invalid)
}

fn without_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Read unambiguous, usable Quarto keys in original file order. CSL JSON
/// must be an array of records with a type and a string or integer id.
pub fn keys(format: Format, source: &str) -> Result<Vec<String>> {
    let mut entries = Entries::default();
    entries.read(format, source)?;
    Ok(entries.ordered)
}

#[derive(Default)]
struct Entries {
    ordered: Vec<String>,
    seen: HashSet<String>,
}

impl Entries {
    fn read(&mut self, format: Format, source: &str) -> Result<()> {
        bounded(source.len())?;
        if source.contains('\0') {
            return Err(invalid());
        }
        let mut collect = |key: String, primary: bool| {
            if self.seen.len() >= MAX_RECORDS
                || !valid_key(&key)
                || (format != Format::CslJson && !reference_domain::portable_citation_key(&key))
                || !self.seen.insert(format.comparable_key(&key).into_owned())
            {
                return Err(invalid());
            }
            if primary {
                self.ordered.push(key);
            }
            Ok(())
        };
        match format {
            Format::CslJson => read_json(source, collect),
            Format::BibTex | Format::BibLaTex => {
                bib::read(without_bom(source), |key| collect(key, true))
            }
        }
    }
}

struct Record {
    id: Id,
    aliases: String,
}

// Pandoc folds CSL variable names such as Other-Ids to lower case.
// Read each key once, including duplicates, without buffering unknown values.
impl<'de> Deserialize<'de> for Record {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        struct Fields;
        impl<'de> de::Visitor<'de> for Fields {
            type Value = Record;

            fn expecting(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                fmt.write_str("CSL JSON record")
            }

            fn visit_map<A: de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> std::result::Result<Record, A::Error> {
                let mut id = None;
                let mut kind = None;
                let mut aliases = None;
                while let Some(key) = map.next_key::<String>()? {
                    if key == "id" && id.is_none() {
                        id = Some(map.next_value()?);
                    } else if key == "type" && kind.is_none() {
                        kind = Some(map.next_value::<String>()?);
                    } else if key.eq_ignore_ascii_case("other-ids") && aliases.is_none() {
                        aliases = Some(map.next_value::<String>()?);
                    } else if ["id", "type", "other-ids"]
                        .iter()
                        .any(|field| field.eq_ignore_ascii_case(&key))
                    {
                        return Err(A::Error::custom("ambiguous record field"));
                    } else {
                        map.next_value::<de::IgnoredAny>()?;
                    }
                }
                if kind.is_none_or(|s| s.trim().is_empty()) {
                    return Err(A::Error::missing_field("type"));
                }
                Ok(Record {
                    id: id.ok_or_else(|| A::Error::missing_field("id"))?,
                    aliases: aliases.unwrap_or_default(),
                })
            }
        }
        deserializer.deserialize_map(Fields)
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Id {
    Text(String),
    Number(u64),
}

const SPACE: [char; 4] = [' ', '\r', '\n', '\t'];

fn array(text: &str) -> Result<&str> {
    without_bom(text)
        .trim_matches(SPACE)
        .strip_prefix('[')
        .and_then(|s| s.strip_suffix(']'))
        .ok_or_else(invalid)
}

// Decode one object at a time so a file full of small records cannot
// allocate an unbounded vector.
fn read_json(source: &str, mut collect: impl FnMut(String, bool) -> Result<()>) -> Result<()> {
    let mut items = array(source)?.trim_start_matches(SPACE);
    if items.is_empty() {
        return Ok(());
    }
    loop {
        if !items.starts_with('{') {
            return Err(invalid());
        }
        let mut records = serde_json::Deserializer::from_str(items).into_iter::<Record>();
        let item = records.next().ok_or_else(invalid)?.map_err(|_| invalid())?;
        collect(
            match item.id {
                Id::Text(key) => key,
                Id::Number(number) => number.to_string(),
            },
            true,
        )?;
        // Alias-only citations are not resolved consistently by citeproc.
        // Reserve those names for collision checks without advertising them
        // as independent, usable bibliography entries.
        for alias in item.aliases.split_whitespace() {
            collect(alias.into(), false)?;
        }
        items = items[records.byte_offset()..].trim_start_matches(SPACE);
        if items.is_empty() {
            return Ok(());
        }
        items = items
            .strip_prefix(',')
            .ok_or_else(invalid)?
            .trim_start_matches(SPACE);
    }
}

// Insert before the original whitespace and closing bracket. The managed
// suffix ends in a record, so the same boundary is recoverable after edits.
fn suffix(format: Format, text: &str) -> Result<usize> {
    if format != Format::CslJson {
        return Ok(text.len());
    }
    Ok(text
        .trim_end_matches(SPACE)
        .strip_suffix(']')
        .ok_or_else(invalid)?
        .trim_end_matches(SPACE)
        .len())
}

/// Recover the exact adopted bytes from the last published file. The caller
/// must verify the current file's digest and the restored original's digest
/// before treating either as authorized input. Lengths count UTF-8 bytes.
pub fn baseline(format: Format, current: &str, original_len: usize) -> Result<String> {
    bounded(current.len())?;
    let inserted = current
        .len()
        .checked_sub(original_len)
        .ok_or_else(invalid)?;
    let end = suffix(format, current)?;
    let start = end.checked_sub(inserted).ok_or_else(invalid)?;
    let mut original = current.get(..start).ok_or_else(invalid)?.to_owned();
    original.push_str(&current[end..]);
    Ok(original)
}

/// Append the complete current managed export to the original, unmodified
/// source. An empty managed string restores the source byte for byte. Key
/// collisions are errors, including case-only differences in BibTeX.
pub fn merge(format: Format, source: &str, managed: &str) -> Result<String> {
    let mut entries = Entries::default();
    entries.read(format, source)?;
    let count = entries.ordered.len();
    if !managed.is_empty() {
        entries.read(format, managed)?;
    }
    if count == entries.ordered.len() {
        return Ok(source.into());
    }
    let (separator, records) = match format {
        Format::CslJson => (
            if count > 0 { "," } else { "" },
            array(managed)?.trim_end_matches(SPACE),
        ),
        Format::BibTex | Format::BibLaTex => (
            if source.is_empty() || source.ends_with('\n') {
                ""
            } else {
                "\n"
            },
            without_bom(managed),
        ),
    };
    let size = source.len() + separator.len() + records.len();
    bounded(size)?;
    let split = suffix(format, source)?;
    let mut result = String::with_capacity(size);
    result.push_str(&source[..split]);
    result.push_str(separator);
    result.push_str(records);
    result.push_str(&source[split..]);
    Ok(result)
}
