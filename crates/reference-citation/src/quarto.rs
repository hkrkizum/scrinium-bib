//! A public, read-only bibliography snapshot for Pandoc and Quarto.
//! Citation order and locators belong to the manuscript, not to CSL records.

mod record;
pub use self::record::public_field;
#[cfg(test)]
mod tests;

use crate::{Error, Result, Warning};
use reference_domain::Reference;
use std::{
    collections::HashMap,
    fs::File,
    io::{self, Read, Seek, Write},
    path::Path,
};

/// Whether the key can be pasted literally in a bracketed Pandoc citation.
/// Consecutive or trailing punctuation can truncate a bare citation. Quarto
/// also reserves prefixes such as "fig-" for its own cross-references.
pub fn valid_key(key: &str) -> bool {
    const RESERVED: &[&str] = &[
        "fig", "tbl", "lst", "sec", "eq", "nte", "wrn", "cau", "tip", "imp", "prf", "rem", "sol",
        "thm", "lem", "cor", "prp", "cnj", "def", "exm", "exr", "alg",
    ];
    if let Some((prefix, _)) = key.split_once('-')
        && RESERVED.iter().any(|p| prefix.eq_ignore_ascii_case(p))
    {
        return false;
    }
    let mut word = false;
    for ch in key.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            word = true;
        } else if word && ":.#$%&-+?<>~/".contains(ch) {
            word = false;
        } else {
            return false;
        }
    }
    word
}

/// An immutable preview of the exact UTF-8 data to be saved.
#[derive(Clone, Debug)]
pub struct Export {
    json: String,
    warnings: Vec<Warning>,
    errors: Vec<Warning>,
}

impl Export {
    /// Inspect a draft, including records requiring corrections.
    pub fn json(&self) -> &str {
        &self.json
    }

    /// Review omissions and differences before publishing.
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// Blocking problems. No records are silently skipped or renumbered.
    pub fn errors(&self) -> &[Warning] {
        &self.errors
    }

    /// Save the reviewed snapshot to a new JSON file in an existing directory.
    pub fn save(&self, path: &Path) -> Result<()> {
        if !self.errors.is_empty() {
            return Err(Error::Invalid("Unresolved bibliography errors".into()));
        }
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            return Err(Error::Invalid("Expected a JSON file".into()));
        }
        let bytes = self.json.as_bytes();
        publish(path, bytes, |file| file.write_all(bytes))?;
        Ok(())
    }
}

/// Prepare one record per selected work, in the supplied order. Preparation is
/// side-effect free, so dismissing the preview never creates an output file.
pub fn prepare(works: &[Reference]) -> Result<Export> {
    if works.is_empty() {
        return Err(Error::Invalid("No selected references".into()));
    }
    let mut keys = HashMap::new();
    let mut ids = HashMap::new();
    for work in works {
        *keys.entry(work.citation_key.as_str()).or_insert(0) += 1;
        *ids.entry(work.id).or_insert(0) += 1;
    }
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut rows = Vec::with_capacity(works.len());
    for work in works {
        let key = work.citation_key.as_str();
        for (failed, message) in [
            (!valid_key(key), "Invalid Quarto key"),
            (keys[key] > 1, "Duplicate Quarto key"),
            (ids[&work.id] > 1, "Duplicate reference"),
            (work.bibliography.title.trim().is_empty(), "Missing title"),
        ] {
            if failed {
                errors.push(Warning {
                    id: work.id,
                    message: message.into(),
                });
            }
        }
        rows.push(record::convert(work, &mut warnings));
    }
    let mut json = serde_json::to_string_pretty(&rows).map_err(io::Error::other)?;
    json.push('\n');
    Ok(Export {
        json,
        warnings,
        errors,
    })
}

fn publish(
    path: &Path,
    expected: &[u8],
    write: impl FnOnce(&mut File) -> io::Result<()>,
) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    let file = staged.as_file_mut();
    write(file)?;
    file.sync_all()?;
    // Check the bytes against the exact serialized preview before publishing.
    // This avoids a second full in-memory copy of the bibliography.
    file.rewind()?;
    let mut buffer = [0u8; 8192];
    for bytes in expected.chunks(buffer.len()) {
        let read = &mut buffer[..bytes.len()];
        file.read_exact(read)?;
        if read != bytes {
            return Err(io::ErrorKind::InvalidData.into());
        }
    }
    if file.read(&mut buffer)? != 0 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    staged.persist_noclobber(path).map_err(|err| err.error)?;
    Ok(())
}
