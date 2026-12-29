//! Read bracketed project citations directly from a saved, unmodified DOCX or ODT.
//! Offsets always refer to decoded UTF-8 text, never to escaped XML bytes.
mod binding;
pub(super) mod reading;
mod visibility;

pub use self::reading::{Emphasis, Paragraph};
use crate::{
    Document, Error, Result,
    fields::{W, kind},
    odt,
    package::{self, DOC, Parts},
};
use reference_citation::quarto::valid_key;
use std::{ops::Range, path::Path};

const BAD: Error = Error::Unsupported;
const MAX_SITES: usize = 10_000;
/// Maximum project references in one native Word CITATION group.
pub const MAX_GROUP: usize = 20;
/// Maximum UTF-8 length of one bracketed citation, including delimiters.
pub const MAX_MARKER_BYTES: usize = 8192;

/// One marker in reading order, before project resolution.
#[derive(Debug, Clone, Eq, PartialEq)]
pub struct Site {
    /// Literal marker, including the brackets, without surrounding prose.
    pub text: String,
    /// Project aliases in the requested citation order.
    pub keys: Vec<String>,
    /// Page number or inclusive range, only for a single citation.
    pub page: Option<String>,
}

/// A manuscript snapshot with zero or more unbound sites.
/// An incomplete preview cannot be bound to a project.
pub struct Draft {
    document: Document,
    scan: Scan,
}

impl Draft {
    /// Inspect project markers without starting Word or opening a library.
    pub fn open(path: &Path) -> Result<Self> {
        Self::from_document(Document::open(path)?)
    }

    /// Return the readable body and the corresponding unbound snapshot.
    /// Syntax issues are localized, but prevent binding even if ignored.
    /// Hidden markers and unsupported stories remain hard errors.
    pub fn preview(path: &Path) -> Result<(Self, Vec<Paragraph>)> {
        let mut paragraphs = Vec::new();
        let draft = Self::read(Document::open(path)?, Some(&mut paragraphs))?;
        Ok((draft, paragraphs))
    }

    /// Inspect an existing input snapshot without racing another read.
    pub fn from_document(document: Document) -> Result<Self> {
        Self::read(document, None)
    }

    fn read(document: Document, preview: Option<&mut Vec<Paragraph>>) -> Result<Self> {
        let info = document.inventory();
        if !info.citations.is_empty()
            || info.bibliography.is_some()
            || info.state.is_some()
            || !info.sources.is_empty()
        {
            return Err(Error::Foreign);
        }
        let scan = if document.is_odt() {
            odt::scan(&document.parts, preview)?
        } else {
            reading::scan(&document.parts, preview)?
        };
        Ok(Self { document, scan })
    }

    /// Valid markers, including repeated works.
    pub fn sites(&self) -> &[Site] {
        &self.scan.sites
    }

    /// Retain a lightweight handle for read-only pages while the project
    /// still has incomplete or unresolved citations.
    pub fn proof(&self) -> Proof {
        Proof {
            path: self.document.path.clone(),
            digest: self.document.digest,
            concealed: self.scan.concealed,
        }
    }

    /// Confirm that the draft still matches the reviewed file.
    pub fn check_current(&self) -> Result<()> {
        self.document.check_current()
    }
}

/// A read-only handle bound to the exact bytes of a validated draft.
pub struct Proof {
    path: std::path::PathBuf,
    digest: [u8; 32],
    concealed: bool,
}

impl Proof {
    /// Read the original draft for a local page proof. No source is opened
    /// a second time after the fingerprint check. Concealed text is removed
    /// in memory since renderers differ on Word's visibility overrides.
    pub fn read(&self) -> Result<Vec<u8>> {
        let input = package::checked_bytes(&self.path, self.digest)?;
        if odt::filename(&self.path) {
            return odt::proof(input);
        }
        if !self.concealed {
            return Ok(input);
        }
        let mut parts = package::unpack(&input)?;
        drop(input);
        mask_concealed(&mut parts)?;
        Ok(package::encode(std::io::Cursor::new(Vec::new()), &parts)?.into_inner())
    }
}

pub(super) struct Original {
    pub(super) parts: Parts,
    pub(super) concealed: bool,
}

// Only renderer input is scrubbed. Word copies keep the original run properties.
pub(super) fn mask_concealed(parts: &mut Parts) -> Result<()> {
    let styles = visibility::Visibility::read(parts)?;
    for (name, bytes) in parts {
        if !name.starts_with("word/") || !name.ends_with(".xml") {
            continue;
        }
        let text = std::str::from_utf8(bytes).map_err(|_| BAD)?;
        let tree = package::parse(text)?;
        let nodes = tree
            .descendants()
            .filter(|n| n.is_element())
            .collect::<Vec<_>>();
        let owners = styles.owners(&nodes);
        let mut clean = String::new();
        let mut start = 0;
        for node in nodes {
            if kind(node) == "t" && node.range().start >= start && styles.unsafe_text(node, &owners)
            {
                clean.push_str(&text[start..node.range().start]);
                start = node.range().end;
            }
        }
        if start != 0 {
            clean.push_str(&text[start..]);
            *bytes = clean.into_bytes().into();
        }
    }
    Ok(())
}

fn page(value: &str) -> Result<String> {
    let number = |s: &str| {
        let s = s.trim();
        if !s.bytes().all(|b| b.is_ascii_digit()) {
            return Err(BAD);
        }
        s.parse::<u32>().ok().filter(|&n| n != 0).ok_or(BAD)
    };
    let locator = value.trim();
    if let Some(n) = locator.strip_prefix("p.") {
        return Ok(number(n)?.to_string());
    }
    let (first, last) = locator
        .strip_prefix("pp.")
        .and_then(|s| s.split_once(['-', '\u{2013}']))
        .ok_or(BAD)?;
    let (first, last) = (number(first)?, number(last)?);
    if last < first {
        return Err(BAD);
    }
    Ok(format!("{first}-{last}"))
}

fn marker(text: &str) -> Result<Site> {
    let body = &text[1..text.len() - 1];
    let (names, page) = match body.split_once(',') {
        Some((names, locator)) => (names, Some(page(locator)?)),
        None => (body, None),
    };
    let mut keys = vec![];
    for item in names.split(';') {
        let key = item.trim().strip_prefix('@').ok_or(BAD)?;
        if keys.len() >= MAX_GROUP || !valid_key(key) || keys.iter().any(|k| k == key) {
            return Err(BAD);
        }
        keys.push(key.to_owned());
    }
    if keys.len() > 1 && page.is_some() {
        return Err(BAD);
    }
    Ok(Site {
        text: text.into(),
        keys,
        page,
    })
}

#[derive(Default)]
pub(super) struct Scan {
    sites: Vec<Site>,
    cuts: Vec<Cut>,
    issues: usize,
    concealed: bool,
}

// Each cut touches exactly one source text fragment. Only the first cut of a
// fragmented marker receives the field. Other cuts remove continuation text.
pub(super) struct Cut {
    pub(super) element: usize,
    pub(super) local: Range<usize>,
    pub(super) insert: Option<usize>,
}

pub(super) fn has_markers(parts: &Parts) -> Result<bool> {
    Ok(!reading::scan(parts, None)?.sites.is_empty())
}
