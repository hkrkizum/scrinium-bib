//! Read closed DOCX and ODT packages and publish independent, validated copies.
//! Native Word fields and the displayed CSL result have separate lifetimes.
mod docx;
pub mod draft;
mod fields;
mod model;
mod odt;
mod package;
mod privacy;
pub use self::privacy::PrivacyField;
pub mod review;
mod scan;
mod state;
mod syntax;

pub use self::model::{Error, Field, Inventory, Rendered, Run};
use self::{fields::Output, model::Result, syntax::Syntax};
use reference_word::xml;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Docx,
    Odt,
}

impl Format {
    fn for_path(path: &Path) -> Option<Self> {
        let ext = path.extension()?;
        if ext.eq_ignore_ascii_case("docx") {
            Some(Self::Docx)
        } else if ext.eq_ignore_ascii_case("odt") {
            Some(Self::Odt)
        } else {
            None
        }
    }

    fn stored_first(self) -> Option<&'static str> {
        (self == Self::Odt).then_some(odt::MIMETYPE)
    }
}

struct Original {
    parts: package::Parts,
    concealed: bool,
}

/// Immutable input snapshot. Reopen after any external edit.
pub struct Document {
    path: PathBuf,
    format: Format,
    syntax: Syntax,
    digest: [u8; 32],
    parts: package::Parts,
    inventory: Inventory,
    spans: Vec<fields::Span>,
    state: state::Store,
    draft_parts: Option<Original>,
    odt_cuts: Vec<scan::Cut>,
    publish_guard: Option<Box<dyn Fn() -> bool + Send + Sync>>,
}

impl Document {
    /// Open a bounded, non-macro, unprotected DOCX or ODT without starting an editor.
    /// Managed DOCX files use their saved notation. Older files default to Standard.
    pub fn open(path: &Path) -> Result<Self> {
        let mut doc = Self::open_with(path, &Syntax::Standard)?;
        if let Some(syntax) = doc.state.syntax() {
            doc.syntax = syntax.clone();
        }
        Ok(doc)
    }

    /// Keep the selected notation for hidden-marker checks and later draft reads.
    /// A conflict with a managed file's saved notation prevents formatting.
    pub fn open_with(path: &Path, syntax: &Syntax) -> Result<Self> {
        if !syntax.valid() {
            return Err(Error::Unsupported);
        }
        let format = Format::for_path(path).ok_or(Error::Invalid)?;
        let (parts, digest) = package::open(path)?;
        let mut doc = Self {
            path: path.into(),
            format,
            syntax: syntax.clone(),
            digest,
            parts,
            inventory: Inventory::default(),
            spans: Vec::new(),
            state: state::Store::default(),
            draft_parts: None,
            odt_cuts: Vec::new(),
            publish_guard: None,
        };
        match format {
            Format::Odt => odt::validate(&doc.parts, syntax)?,
            Format::Docx => {
                docx::validate(&doc.parts)?;
                doc.refresh_word()?;
            }
        }
        Ok(doc)
    }

    /// Whether this is an OpenDocument manuscript, with no native Word fields.
    pub fn is_odt(&self) -> bool {
        self.format == Format::Odt
    }

    fn require_word(&self) -> Result<()> {
        if self.is_odt() || !self.inventory.group_pages.is_empty() {
            return Err(Error::Unsupported);
        }
        Ok(())
    }

    // Binding changes Word fields and sources in memory. Keep the original
    // file fingerprint and project guard attached to the reviewed snapshot.
    fn refresh_word(&mut self) -> Result<()> {
        let mut inventory = Inventory::default();
        let spans = fields::scan(&self.parts, &mut inventory)?;
        let state = state::Store::read(&self.parts, &mut inventory)?;
        if state.syntax().is_some() && inventory.citations.is_empty() {
            return Err(Error::Invalid);
        }
        self.inventory = inventory;
        self.spans = spans;
        self.state = state;
        Ok(())
    }

    /// Check an external project snapshot immediately before publishing
    /// a completed archive. A failed check leaves the destination untouched.
    #[must_use]
    pub fn with_publish_guard(
        mut self,
        current: impl Fn() -> bool + Send + Sync + 'static,
    ) -> Self {
        // A style check must not overwrite a previously registered project
        // check. All dependencies remain authoritative at publication time.
        let previous = self.publish_guard.take();
        self.publish_guard = Some(Box::new(move || {
            previous.as_ref().is_none_or(|check| check()) && current()
        }));
        self
    }

    /// Revalidate the source and project immediately before publishing any
    /// derived output, including a potentially slow PDF conversion.
    pub fn check_publication(&self) -> Result<()> {
        self.check_current()?;
        if self.publish_guard.as_ref().is_some_and(|check| !check()) {
            return Err(Error::Changed);
        }
        Ok(())
    }

    /// Refuse to export any reviewed data after the file on disk changed.
    pub fn check_current(&self) -> Result<()> {
        package::check_current(&self.path, self.digest)
    }

    fn publish(&self, target: &Path, parts: &package::Parts) -> Result<()> {
        if Format::for_path(target) != Some(self.format) {
            return Err(Error::Destination);
        }
        package::publish(target, parts, self.format.stored_first(), || {
            self.check_publication()
        })
    }

    /// Check conventional DOCX or ODT metadata paths in this validated snapshot.
    /// An empty result does not prove the absence of personal information.
    pub fn privacy_fields(&self) -> Result<Vec<PrivacyField>> {
        privacy::fields(&self.parts, self.is_odt())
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

    fn has_markers(&self) -> Result<bool> {
        let saved = self.state.saved_results(&self.inventory, &self.spans)?;
        Ok(
            !docx::reading::scan(&self.parts, &self.syntax, None, &saved)?
                .sites
                .is_empty(),
        )
    }

    /// Reject additional typed citations in a managed manuscript before
    /// rendering. An exact, unmodified standard archive can still be copied.
    pub fn verify_for_formatting(&self) -> Result<()> {
        self.verify()?;
        if !self.is_odt()
            && self.draft_parts.is_none()
            && (self.state.syntax().is_some_and(|s| s != &self.syntax) || self.has_markers()?)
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
        self.publish(destination, &parts)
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
        self.publish(destination, &parts)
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
            docx::visibility::mask_concealed(&mut parts)?;
        }
        let data = package::encode(
            std::io::Cursor::new(Vec::new()),
            &parts,
            self.format.stored_first(),
        )?;
        self.check_publication()?;
        Ok(data.into_inner())
    }

    fn freeze(&self, destination: &Path, rendered: Option<&Rendered>) -> Result<()> {
        self.publish(destination, &self.frozen_parts(rendered)?)
    }

    fn frozen_parts(&self, rendered: Option<&Rendered>) -> Result<package::Parts> {
        self.verify_for_formatting()?;
        let mut parts = self.parts.clone();
        if self.is_odt() {
            odt::write::rewrite(
                &mut parts,
                &self.odt_cuts,
                rendered.ok_or(Error::Unsupported)?,
            )?;
            return Ok(parts);
        }
        fields::rewrite(&mut parts, &self.spans, Output::Static(rendered))?;
        if let Some(original) = &self.draft_parts {
            // A draft never had a Word source store. Retain the original
            // relationships and content types, including any unrelated XML.
            let body = parts.remove(docx::DOC).ok_or(Error::Invalid)?;
            parts = original.parts.clone();
            parts.insert(docx::DOC.into(), body);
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
            self.publish(destination, &parts)
        } else {
            self.publish(destination, &self.parts)
        }
    }
}
