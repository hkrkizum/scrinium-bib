//! Read bracketed project citations directly from a saved, unmodified DOCX or ODT.
//! Offsets always refer to decoded UTF-8 text, never to escaped XML bytes.
mod binding;

pub use crate::scan::{Emphasis, Paragraph};
pub use crate::syntax::{MAX_GROUP, MAX_MARKER_BYTES, Site, Syntax, valid_locator};
use crate::{
    Document, Format, docx,
    model::{Error, Result},
    odt, package,
    scan::Scan,
};
use std::path::Path;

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
            odt::reading::scan(&document.parts, &document.syntax, preview)?
        } else {
            docx::reading::scan(&document.parts, &document.syntax, preview, &[])?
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
            format: self.document.format,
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
    format: Format,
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
        if self.format == Format::Odt {
            return odt::proof(input);
        }
        if !self.concealed {
            return Ok(input);
        }
        let mut parts = package::archive(&input)?;
        docx::validate(&parts)?;
        drop(input);
        docx::visibility::mask_concealed(&mut parts)?;
        Ok(package::encode(
            std::io::Cursor::new(Vec::new()),
            &parts,
            self.format.stored_first(),
        )?
        .into_inner())
    }
}
