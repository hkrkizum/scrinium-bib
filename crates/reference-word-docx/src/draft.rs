//! Read bracketed project citations directly from a saved, unmodified DOCX or ODT.
//! Offsets always refer to decoded UTF-8 text, never to escaped XML bytes.
mod binding;
pub(super) mod reading;
mod syntax;
mod visibility;

pub use self::reading::{Emphasis, Paragraph};
pub use self::syntax::{Syntax, valid_locator};
use crate::{
    Document, Error, Result,
    fields::{W, kind},
    odt,
    package::{self, DOC, Parts},
};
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
    /// Page range or labeled chapter/section, only for a single citation.
    pub page: Option<String>,
    /// Local prefix, suffix and author suppression, never the cited page.
    pub modifiers: reference_word::protocol::Options,
}

/// A manuscript snapshot with zero or more unbound sites.
/// An incomplete preview cannot be bound to a project.
pub struct Draft {
    document: Document,
    scan: Scan,
}

impl Draft {
    /// Per-work locators for a group in reading order. A single work
    /// still exposes its page directly through the site's page field.
    pub fn group_pages(&self, index: usize) -> Option<&[String]> {
        self.scan.group_pages.get(&index).map(Vec::as_slice)
    }

    /// Inspect project markers without starting Word or opening a library.
    pub fn open(path: &Path) -> Result<Self> {
        Self::open_with(path, &Syntax::Standard)
    }

    /// Read only the selected notation, rejecting any malformed markers.
    pub fn open_with(path: &Path, syntax: &Syntax) -> Result<Self> {
        Self::from_document(Document::open_with(path, syntax)?)
    }

    /// Return the readable body and the corresponding unbound snapshot.
    /// Syntax issues are localized, but prevent binding even if ignored.
    /// Hidden markers and unsupported stories remain hard errors.
    pub fn preview(path: &Path) -> Result<(Self, Vec<Paragraph>)> {
        Self::preview_with(path, &Syntax::Standard)
    }

    /// Preview one project notation. Text using other delimiters remains prose.
    pub fn preview_with(path: &Path, syntax: &Syntax) -> Result<(Self, Vec<Paragraph>)> {
        let mut paragraphs = Vec::new();
        let draft = Self::read(Document::open_with(path, syntax)?, Some(&mut paragraphs))?;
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
            odt::scan(&document.parts, &document.syntax, preview)?
        } else {
            reading::scan(&document.parts, &document.syntax, preview, &[])?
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
    /// Verify a saved draft without constructing or rendering the proof.
    pub fn check_current(&self) -> Result<()> {
        package::check_current(&self.path, self.digest)
    }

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
        if !package::word_xml(name) {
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

#[derive(Default)]
pub(super) struct Scan {
    sites: Vec<Site>,
    group_pages: std::collections::BTreeMap<usize, Vec<String>>,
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

pub(super) fn has_markers(doc: &Document) -> Result<bool> {
    let saved = doc.state.saved_results(&doc.inventory, &doc.spans)?;
    Ok(!reading::scan(&doc.parts, &doc.syntax, None, &saved)?
        .sites
        .is_empty())
}
