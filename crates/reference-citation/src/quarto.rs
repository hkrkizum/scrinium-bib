//! A public, read-only bibliography snapshot for Pandoc and Quarto.
//! Citation order and locators belong to the manuscript, not to CSL records.

mod bib;
pub mod existing;
mod record;
pub mod scan;
pub use self::record::public_field;
#[cfg(test)]
mod tests;

use crate::{Error, Result, Warning};
use reference_domain::Reference;
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::HashMap,
    fs::File,
    io::{self, Read, Seek, Write},
    path::Path,
};

/// A stable alias for existing non-ASCII keys. Only the original spelling
/// participates, so edits, selection order and output format cannot change it.
/// The export checks for collisions with both aliases and literal ASCII keys.
pub fn citation_key(original: &str) -> Cow<'_, str> {
    if original.is_ascii() {
        return Cow::Borrowed(original);
    }
    let digest: String = Sha256::digest(original.as_bytes())
        .iter()
        .take(8)
        .map(|b| format!("{b:02x}"))
        .collect();
    Cow::Owned(format!("q2{digest}"))
}

/// Whether the key can be pasted literally in a bracketed Q2 citation.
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
        if ch.is_ascii_alphanumeric() || ch == '_' {
            word = true;
        } else if word && ":.#$%&-+?<>~/".contains(ch) {
            word = false;
        } else {
            return false;
        }
    }
    word
}

/// UTF-8 bibliography formats accepted by Quarto.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Format {
    /// Pandoc's Citation Style Language JSON.
    #[default]
    #[serde(rename = "csl_json")]
    CslJson,
    /// Modern .bib dialect, including ISO publication dates.
    #[serde(rename = "bib_latex")]
    BibLaTex,
    /// Traditional .bib entries for legacy BibTeX tools.
    #[serde(rename = "bib_tex")]
    BibTex,
}

impl Format {
    /// File suffix without a leading dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::CslJson => "json",
            Self::BibLaTex | Self::BibTex => "bib",
        }
    }

    /// Display name for the selected bibliography dialect.
    pub fn label(self) -> &'static str {
        match self {
            Self::CslJson => "CSL JSON",
            Self::BibLaTex => "BibLaTeX",
            Self::BibTex => "BibTeX",
        }
    }

    fn comparable_key(self, key: &str) -> std::borrow::Cow<'_, str> {
        if self == Self::BibTex {
            key.to_ascii_lowercase().into()
        } else {
            key.into()
        }
    }
}

/// An immutable preview of the exact UTF-8 data to be saved.
#[derive(Clone, Debug)]
pub struct Export {
    format: Format,
    content: String,
    warnings: Vec<Warning>,
    errors: Vec<Warning>,
}

impl Export {
    /// Backwards-compatible accessor for the CSL JSON returned by [prepare].
    /// For [prepare_as], use [Self::content] to read the selected format.
    pub fn json(&self) -> &str {
        self.content()
    }

    /// Exact output dialect, even when two dialects share the same suffix.
    pub fn format(&self) -> Format {
        self.format
    }

    /// Inspect the draft, including records requiring corrections.
    pub fn content(&self) -> &str {
        &self.content
    }

    /// Review omissions and differences before publishing.
    pub fn warnings(&self) -> &[Warning] {
        &self.warnings
    }

    /// Blocking problems. No records are silently skipped or renumbered.
    pub fn errors(&self) -> &[Warning] {
        &self.errors
    }

    /// Save the reviewed snapshot to a new file in an existing directory.
    pub fn save(&self, path: &Path) -> Result<()> {
        if !self.errors.is_empty() {
            return Err(Error::Invalid("Unresolved bibliography errors".into()));
        }
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case(self.format.extension()))
        {
            return Err(Error::Invalid(
                "Incorrect bibliography file extension".into(),
            ));
        }
        let bytes = self.content.as_bytes();
        publish(path, bytes, |file| file.write_all(bytes))?;
        Ok(())
    }
}

/// Prepare one record per selected work, in the supplied order. Preparation is
/// side-effect free, so dismissing the preview never creates an output file.
pub fn prepare(works: &[Reference]) -> Result<Export> {
    prepare_as(works, Format::CslJson)
}

/// Prepare one record per selected work using the same public field policy.
pub fn prepare_as(works: &[Reference], format: Format) -> Result<Export> {
    if works.is_empty() {
        return Err(Error::Invalid("No selected references".into()));
    }
    let mut keys = HashMap::new();
    let mut ids = HashMap::new();
    let resolved: Vec<_> = works
        .iter()
        .map(|work| citation_key(work.citation_key.as_str()))
        .collect();
    for (work, key) in works.iter().zip(&resolved) {
        *keys.entry(format.comparable_key(key)).or_insert(0) += 1;
        *ids.entry(work.id).or_insert(0) += 1;
    }
    let mut errors = Vec::new();
    let mut warnings = Vec::new();
    let mut rows = Vec::new();
    let mut content = String::new();
    for (work, key) in works.iter().zip(&resolved) {
        let key = key.as_ref();
        if key != work.citation_key.as_str() {
            warnings.push(Warning {
                id: work.id,
                message: "Quarto key alias".into(),
            });
        }
        for (failed, message) in [
            (!valid_key(key), "Invalid Quarto key"),
            (
                format != Format::CslJson && key.contains(['#', '%', '$', '&', '~']),
                "Invalid BibTeX key",
            ),
            (
                keys[&format.comparable_key(key)] > 1,
                "Duplicate Quarto key",
            ),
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
        let mut row = record::convert(work, &mut warnings, format == Format::CslJson);
        if format == Format::CslJson {
            row.insert("id".into(), key.into());
            rows.push(row);
        } else {
            bib::append(&mut content, format, work, key, row, &mut warnings);
        }
    }
    if format == Format::CslJson {
        content = serde_json::to_string_pretty(&rows).map_err(io::Error::other)?;
        content.push('\n');
    }
    Ok(Export {
        format,
        content,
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
