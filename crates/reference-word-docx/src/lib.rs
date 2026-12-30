//! Read closed DOCX and ODT packages and publish independent, validated copies.
//! Native Word fields and the displayed CSL result have separate lifetimes.
pub mod draft;
mod fields;
mod odt;
mod package;
mod privacy;
pub use self::privacy::PrivacyField;
pub mod review;
mod state;

use self::fields::Output;
use reference_word::xml;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

/// Failures are deliberately free of manuscript contents and paths.
#[derive(Debug, thiserror::Error, Clone, Copy, PartialEq, Eq)]
pub enum Error {
    /// Could not read or write a file.
    #[error("Document I/O failure")]
    Io,
    /// Missing, duplicate or malformed package data.
    #[error("Invalid document structure")]
    Invalid,
    /// Unsafe edit context, unsupported field or unexpected content.
    #[error("Unsupported document or field structure")]
    Unsupported,
    /// An unmanaged citation or another citation engine was detected.
    #[error("References from another citation manager")]
    Foreign,
    /// Citation without an unambiguous matching source.
    #[error("Missing or ambiguous Word source")]
    Unresolved,
    /// Locked display, code or source no longer matches its saved version.
    #[error("Manually changed Word field or source")]
    Edited,
    /// Resource limit reached.
    #[error("Document exceeds processing limits")]
    TooLarge,
    /// Output already exists or is not a matching destination.
    #[error("A new destination with the original file type is required")]
    Destination,
    /// The file changed after it was opened.
    #[error("Source document changed during review")]
    Changed,
}

type Result<T> = std::result::Result<T, Error>;

/// A citation or bibliography in the main story.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Field {
    /// Original complete instruction, including switches.
    pub code: String,
    /// Document-local source tags in citation order. Empty for a bibliography.
    pub tags: Vec<String>,
    /// Plain display, with line breaks between bibliography entries.
    pub text: String,
    /// Word's field lock, independent of the document protection state.
    pub locked: bool,
}

/// Inspection is also available for documents with unresolved references.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Inventory {
    /// Every citation in document order, retaining repeated works.
    pub citations: Vec<Field>,
    /// The one existing Word bibliography, if present.
    pub bibliography: Option<Field>,
    /// Standalone source XML including the inherited bibliography namespace.
    pub sources: Vec<String>,
    /// Application-owned public snapshot for reformatting on another computer.
    pub state: Option<String>,
    /// Draft-only per-work locators keyed by zero-based citation position.
    /// Word fields cannot represent multiple pages per group or a chapter/section label.
    pub group_pages: std::collections::BTreeMap<usize, Vec<String>>,
}

/// One text span in a preformatted CSL result.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Run {
    /// Plain text, never interpreted as XML or a Word field code.
    pub text: String,
    /// Italic text.
    pub italic: bool,
    /// Bold text.
    pub bold: bool,
    /// Raised text.
    pub superscript: bool,
    /// Lowered text.
    pub subscript: bool,
}

/// Fully formatted output in the same order as the inspected document.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Rendered {
    /// One group of runs per citation, including repeated works.
    pub citations: Vec<Vec<Run>>,
    /// One group of runs per bibliography entry.
    pub bibliography: Vec<Vec<Run>>,
}

/// Immutable input snapshot. Reopen after any external edit.
pub struct Document {
    path: PathBuf,
    syntax: draft::Syntax,
    digest: [u8; 32],
    parts: package::Parts,
    inventory: Inventory,
    spans: Vec<fields::Span>,
    state: state::Store,
    draft_parts: Option<draft::Original>,
    odt_cuts: Option<Vec<draft::Cut>>,
    publish_guard: Option<Box<dyn Fn() -> bool + Send + Sync>>,
}

impl Document {
    /// Open a bounded, non-macro, unprotected DOCX or ODT without starting an editor.
    /// Managed DOCX files use their saved notation. Older files default to Standard.
    pub fn open(path: &Path) -> Result<Self> {
        let mut doc = Self::open_with(path, &draft::Syntax::Standard)?;
        if let Some(syntax) = doc.state.syntax() {
            doc.syntax = syntax.clone();
        }
        Ok(doc)
    }

    /// Keep the selected notation for hidden-marker checks and later draft reads.
    /// A conflict with a managed file's saved notation prevents formatting.
    pub fn open_with(path: &Path, syntax: &draft::Syntax) -> Result<Self> {
        if !syntax.valid() {
            return Err(Error::Unsupported);
        }
        let (parts, digest) = package::open(path, syntax)?;
        if odt::filename(path) {
            return Ok(Self {
                path: path.into(),
                syntax: syntax.clone(),
                digest,
                parts,
                inventory: Inventory::default(),
                spans: Vec::new(),
                state: state::Store::default(),
                draft_parts: None,
                odt_cuts: Some(Vec::new()),
                publish_guard: None,
            });
        }
        Self::from_parts(path.into(), parts, digest, syntax.clone())
    }

    /// Whether this is an OpenDocument manuscript, with no native Word fields.
    pub fn is_odt(&self) -> bool {
        self.odt_cuts.is_some()
    }

    fn require_word(&self) -> Result<()> {
        if self.is_odt() || !self.inventory.group_pages.is_empty() {
            return Err(Error::Unsupported);
        }
        Ok(())
    }

    fn from_parts(
        path: PathBuf,
        parts: package::Parts,
        digest: [u8; 32],
        syntax: draft::Syntax,
    ) -> Result<Self> {
        let mut inventory = Inventory::default();
        let spans = fields::scan(&parts, &mut inventory)?;
        let state = state::Store::read(&parts, &mut inventory)?;
        if state.syntax().is_some() && inventory.citations.is_empty() {
            return Err(Error::Invalid);
        }
        Ok(Self {
            path,
            syntax,
            digest,
            parts,
            inventory,
            spans,
            state,
            draft_parts: None,
            odt_cuts: None,
            publish_guard: None,
        })
    }

    /// Check an external project snapshot immediately before publishing
    /// a completed archive. A failed check leaves the destination untouched.
    #[must_use]
    pub fn with_publish_guard(
        mut self,
        current: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        self.publish_guard = Some(Box::new(current));
        self
    }

    /// Inspect fields even if a selected tag is unresolved.
    pub fn inventory(&self) -> &Inventory {
        &self.inventory
    }

    /// Check source ownership, revision chains and prior locked results.
    pub fn verify(&self) -> Result<()> {
        let info = &self.inventory;
        // Never silently coalesce pages when two aliases resolve to a single tag.
        if info.citations.is_empty()
            || info.group_pages.iter().any(|(&index, pages)| {
                info.citations
                    .get(index)
                    .is_none_or(|site| site.tags.len() != pages.len())
            })
        {
            return Err(Error::Unresolved);
        }
        let mut records = info
            .sources
            .iter()
            .map(|s| xml::parse_source(s).map_err(|_| Error::Unresolved))
            .collect::<Result<Vec<_>>>()?;
        let mut tags = HashSet::new();
        for source in &records {
            if !tags.insert(source.tag.to_ascii_lowercase()) {
                return Err(Error::Unresolved);
            }
            if source
                .managed
                .as_ref()
                .is_some_and(|m| m.fingerprint != source.fingerprint)
            {
                return Err(Error::Edited);
            }
        }
        let uses = info
            .citations
            .iter()
            .enumerate()
            .flat_map(|(i, site)| site.tags.iter().map(move |t| (i as u32, t.clone())))
            .collect::<Vec<_>>();
        xml::resolve_history(&mut records, &info.sources, &uses).map_err(|_| Error::Unresolved)?;
        let mut owned = HashSet::new();
        let mut identities = HashSet::new();
        for source in &records {
            if let Some(m) = &source.managed {
                if !identities.insert((&m.library_id, m.reference_id)) {
                    return Err(Error::Unresolved);
                }
                owned.insert(source.tag.as_str());
            }
        }
        for (_, tag) in &uses {
            if !tags.contains(&tag.to_ascii_lowercase()) {
                return Err(Error::Unresolved);
            }
            if !owned.contains(tag.as_str()) {
                return Err(Error::Foreign);
            }
        }
        self.state.verify(info)
    }

    /// Reject additional typed citations in a managed manuscript before
    /// rendering. An exact, unmodified standard archive can still be copied.
    pub fn verify_for_formatting(&self) -> Result<()> {
        self.verify()?;
        if !self.is_odt()
            && self.draft_parts.is_none()
            && (self.state.syntax().is_some_and(|s| s != &self.syntax) || draft::has_markers(self)?)
        {
            return Err(Error::Unsupported);
        }
        Ok(())
    }

    /// Write locked results while retaining the Word field codes and source data.
    /// The caller is responsible for supplying public snapshot data only.
    pub fn csl_copy(&self, destination: &Path, rendered: &Rendered, state: &str) -> Result<()> {
        self.require_word()?;
        self.verify_for_formatting()?;
        let mut parts = self.parts.clone();
        let info = fields::rewrite(&mut parts, &self.spans, Output::Locked(rendered))?;
        self.state
            .update(&mut parts, &self.syntax, &info, Some(state))?;
        package::publish(self, destination, &parts)
    }

    /// Display a formatted draft with editable Word fields. Word may apply
    /// its own bibliography style the next time those fields are updated.
    pub fn word_rendered_copy(&self, destination: &Path, rendered: &Rendered) -> Result<()> {
        self.require_word()?;
        self.verify_for_formatting()?;
        if self.inventory.state.is_some() {
            return Err(Error::Unsupported);
        }
        let mut parts = self.parts.clone();
        let info = fields::rewrite(&mut parts, &self.spans, Output::Editable(rendered))?;
        self.state.update(&mut parts, &self.syntax, &info, None)?;
        package::publish(self, destination, &parts)
    }

    /// Freeze the selected style directly, without exposing an intermediate file.
    pub fn submission_rendered_copy(&self, destination: &Path, rendered: &Rendered) -> Result<()> {
        self.freeze(destination, Some(rendered))
    }

    /// Freeze the existing display. Remove only owned fields, source records
    /// and Scrinium snapshot parts. Other document metadata is left untouched.
    pub fn submission_copy(&self, destination: &Path) -> Result<()> {
        self.require_word()?;
        self.freeze(destination, None)
    }

    /// Provide a bounded, field-free document for a local page renderer. Use the
    /// same structure as a submission copy, omitting concealed text without
    /// modifying the original document or creating a named manuscript.
    pub fn submission_bytes(&self, rendered: &Rendered) -> Result<Vec<u8>> {
        let mut parts = self.frozen_parts(Some(rendered))?;
        if !self.is_odt() && self.draft_parts.as_ref().is_none_or(|d| d.concealed) {
            draft::mask_concealed(&mut parts)?;
        }
        let data = package::encode(std::io::Cursor::new(Vec::new()), &parts)?;
        self.check_publication()?;
        Ok(data.into_inner())
    }

    fn freeze(&self, destination: &Path, rendered: Option<&Rendered>) -> Result<()> {
        package::publish(self, destination, &self.frozen_parts(rendered)?)
    }

    fn frozen_parts(&self, rendered: Option<&Rendered>) -> Result<package::Parts> {
        self.verify_for_formatting()?;
        let mut parts = self.parts.clone();
        if let Some(cuts) = &self.odt_cuts {
            odt::rewrite(&mut parts, cuts, rendered.ok_or(Error::Unsupported)?)?;
            return Ok(parts);
        }
        fields::rewrite(&mut parts, &self.spans, Output::Static(rendered))?;
        if let Some(original) = &self.draft_parts {
            // A draft never had a Word source store. Retain the original
            // relationships and content types, including any unrelated XML.
            let body = parts.remove(package::DOC).ok_or(Error::Invalid)?;
            parts = original.parts.clone();
            parts.insert(package::DOC.into(), body);
        } else {
            self.state.remove(&mut parts)?;
        }
        Ok(parts)
    }

    /// Copy an unlocked Word document unchanged. A newly bound draft also
    /// carries its selected notation alongside the editable fields and sources.
    pub fn word_standard_copy(&self, destination: &Path) -> Result<()> {
        self.require_word()?;
        self.verify()?;
        if self.inventory.state.is_some() {
            return Err(Error::Unsupported);
        }
        if self.draft_parts.is_some() {
            let mut parts = self.parts.clone();
            self.state
                .update(&mut parts, &self.syntax, &self.inventory, None)?;
            package::publish(self, destination, &parts)
        } else {
            package::publish(self, destination, &self.parts)
        }
    }
}

fn digest(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
