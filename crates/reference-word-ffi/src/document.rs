//! Document-local Word edits. Automation supplies typed reads and a narrow
//! set of writes. No Office pointer, field text or document name leaves the STA.

use crate::{InspectionError as Failure, inspection::Properties};
use reference_word::{Blocked, Snapshot, Source, Step, xml};
use std::{
    cell::Cell,
    collections::{HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

#[cfg(test)]
mod tests;

const CITATION: i32 = 96;
const BIBLIOGRAPHY: i32 = 97;
const MAIN: i32 = 1;
const INSERTION: i32 = 1;
const NO_PROTECTION: i32 = -1;

#[derive(Debug, PartialEq)]
enum Field<'a> {
    Citation(&'a str),
    Bibliography,
    Unrelated,
}

fn valid_tag(tag: &str) -> bool {
    !tag.is_empty() && tag.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn check_switches<'a>(mut parts: impl Iterator<Item = &'a str>) -> Result<(), Blocked> {
    while let Some(name) = parts.next() {
        match (name.to_ascii_lowercase().as_str(), parts.next()) {
            (r"\l", Some(locale)) if locale.parse::<u32>().is_ok() => (),
            (r"\*", Some(value)) if value.eq_ignore_ascii_case("MERGEFORMAT") => (),
            _ => return Err(Blocked::UnsupportedFields),
        }
    }
    Ok(())
}

fn citation_tag(code: &str) -> Result<&str, Blocked> {
    let mut parts = code.split_whitespace();
    if !parts
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("CITATION"))
    {
        return Err(Blocked::UnsupportedFields);
    }
    let raw = parts.next().ok_or(Blocked::UnsupportedFields)?;
    let tag = raw
        .strip_prefix('"')
        .and_then(|t| t.strip_suffix('"'))
        .unwrap_or(raw);
    if !valid_tag(tag) {
        return Err(Blocked::UnsupportedFields);
    }
    check_switches(parts)?;
    Ok(tag)
}

fn replace_tag(code: &str, old: &str, new: &str) -> Result<String, Blocked> {
    let tag = citation_tag(code)?;
    if tag != old {
        return Err(Blocked::DocumentChanged);
    }
    if !valid_tag(new) {
        return Err(Blocked::UnsupportedFields);
    }
    // Locate the second token, even when the tag is a substring of CITATION.
    let rest = code
        .trim_start()
        .get("CITATION".len()..)
        .ok_or(Blocked::UnsupportedFields)?
        .trim_start();
    let offset = code.len() - rest.len() + usize::from(rest.starts_with('"'));
    let mut replacement = code.to_owned();
    replacement.replace_range(offset..offset + tag.len(), new);
    Ok(replacement)
}

fn classify(kind: i32, code: &str, main: bool) -> Result<Field<'_>, Blocked> {
    let mut parts = code.split_whitespace();
    let first = parts
        .next()
        .ok_or(Blocked::UnsupportedFields)?
        .to_ascii_uppercase();
    match (kind, first.as_str()) {
        (CITATION, "CITATION") if main => Ok(Field::Citation(citation_tag(code)?)),
        (BIBLIOGRAPHY, "BIBLIOGRAPHY") if main => {
            check_switches(parts)?;
            Ok(Field::Bibliography)
        }
        (_, "ADDIN") => {
            let upper = code.to_ascii_uppercase();
            if upper.contains("EN.CITE")
                || upper.contains("EN.REFLIST")
                || upper.contains("ENDNOTE")
            {
                Err(Blocked::Cwyw)
            } else {
                Err(Blocked::OtherBibliography)
            }
        }
        (33, "PAGE") | (26, "NUMPAGES") | (66, "SECTIONPAGES") | (88, "HYPERLINK") => {
            Ok(Field::Unrelated)
        }
        _ => Err(Blocked::UnsupportedFields),
    }
}

impl From<Failure> for Blocked {
    fn from(e: Failure) -> Self {
        match e {
            Failure::Busy => Self::Busy,
            Failure::Changed => Self::DocumentChanged,
            Failure::WordUnavailable => Self::WordNotRunning,
            Failure::NoDocument => Self::NoDocument,
            Failure::Automation(_) | Failure::InvalidValue => Self::Disconnected,
        }
    }
}

pub(crate) trait Automation: Properties + Clone {
    fn text(&self, key: &'static str) -> Result<String, Failure>;
    fn item(&self, index: u32) -> Result<Self, Failure>;
    fn stories(&self) -> Result<Vec<Self>, Failure>;
    fn next_story(&self) -> Result<Option<Self>, Failure>;
    fn inside(&self, info: i32) -> Result<bool, Failure>;
    fn add_source(&self, xml: &str, live: &Cell<bool>) -> Result<(), Failure>;
    fn add_field(
        &self,
        range: &Self,
        kind: i32,
        text: &str,
        live: &Cell<bool>,
    ) -> Result<Self, Failure>;
    fn update(&self, live: &Cell<bool>) -> Result<(), Failure>;
    fn set_text(&self, text: &str, live: &Cell<bool>) -> Result<(), Failure>;
}

struct Scan<T> {
    data: Snapshot,
    xml: Vec<String>,
    fields: Vec<(T, String)>,
    bibliography: Option<(T, String, u32)>,
}

impl<T: Automation> Scan<T> {
    fn read_story(&mut self, story: &T, revision: &mut DefaultHasher) -> Result<(), Blocked> {
        let kind = story.integer("StoryType")?;
        kind.hash(revision);
        story.position("Start")?.hash(revision);
        story.position("End")?.hash(revision);
        story.text("Text")?.hash(revision);
        self.data.tracked_changes |= story.child("Revisions")?.position("Count")? != 0;
        self.data.unsupported_fields |= story.child("ContentControls")?.position("Count")? != 0;
        let fields = story.child("Fields")?;
        for i in 1..=fields.position("Count")? {
            let field = fields.item(i)?;
            let code = field.child("Code")?;
            let text = code.text("Text")?;
            let start = code
                .position("Start")?
                .checked_sub(1)
                .ok_or(Blocked::UnsupportedFields)?;
            let ty = field.integer("Type")?;
            (start, ty, &text).hash(revision);
            if code.child("Fields")?.position("Count")? != 0
                || field.child("Result")?.child("Fields")?.position("Count")? != 0
            {
                self.data.unsupported_fields = true;
            }
            match classify(ty, &text, kind == MAIN) {
                Ok(Field::Citation(tag)) => {
                    self.data.unsupported_fields |= field.flag("Locked")?;
                    self.data.citations.push((start, tag.to_owned()));
                    self.fields.push((field, text));
                }
                Ok(Field::Bibliography) => {
                    self.data.unsupported_fields |= field.flag("Locked")?;
                    self.data.bibliographies += 1;
                    self.bibliography = Some((field, text, start));
                }
                Ok(Field::Unrelated) => (),
                Err(Blocked::Cwyw) => self.data.cwyw = true,
                Err(Blocked::OtherBibliography) => self.data.other_bibliography = true,
                Err(_) => self.data.unsupported_fields = true,
            }
        }
        Ok(())
    }

    // Validate a prospective revision against the complete final history
    // before adding an immutable source to Word.
    fn preflight(&self, current: &Snapshot, source: &Source, raw: &str) -> Result<(), Blocked> {
        let record = source.managed.as_ref().ok_or(Blocked::AmbiguousSource)?;
        let matches = |s: &Source| {
            s.managed.as_ref().is_some_and(|r| {
                r.library_id == record.library_id && r.reference_id == record.reference_id
            })
        };
        let mut citations = current.citations.clone();
        if let Some(old) = current.sources.iter().find(|s| matches(s)) {
            if !citations.iter().any(|(_, tag)| *tag == old.tag) {
                return Err(Blocked::MissingSource);
            }
            for (_, tag) in &mut citations {
                if *tag == old.tag {
                    tag.clone_from(&source.tag);
                }
            }
        }
        let mut records = self.data.sources.clone();
        records.push(source.clone());
        let mut xml = self.xml.clone();
        xml.push(raw.to_owned());
        xml::resolve_history(&mut records, &xml, &citations)?;
        if records.iter().filter(|s| matches(s)).count() != 1 {
            return Err(Blocked::AmbiguousSource);
        }
        Ok(())
    }

    fn resolve(&self) -> Result<Snapshot, Blocked> {
        let mut model = self.data.clone();
        xml::resolve_history(&mut model.sources, &self.xml, &model.citations)?;
        Ok(model)
    }
}

/// Keep this target and its last checked model on the Word STA.
pub(crate) struct Target<T> {
    app: T,
    doc: T,
    window: T,
    name: String,
    id: String,
    last: Cell<Option<Snapshot>>,
    added: Cell<Option<String>>,
    active: Rc<Cell<bool>>,
}

impl<T: Automation> Target<T> {
    fn check_host(app: &T) -> Result<(), Blocked> {
        // ActiveDocument may still name an editable window behind Protected View.
        if app.child("ProtectedViewWindows")?.position("Count")? != 0 {
            return Err(Blocked::Protected);
        }
        if app.child("Documents")?.position("Count")? == 0 {
            return Err(Blocked::NoDocument);
        }
        Ok(())
    }

    pub(crate) fn open(app: T) -> Result<Self, Blocked> {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self::check_host(&app)?;
        let doc = app.child("ActiveDocument")?;
        let name = doc.name()?;
        let window = app.child("ActiveWindow")?;
        let target = Self {
            app,
            doc,
            window,
            name,
            id: NEXT.fetch_add(1, Ordering::Relaxed).to_string(),
            last: Cell::default(),
            added: Cell::default(),
            active: Rc::new(Cell::new(true)),
        };
        target.selection()?;
        Ok(target)
    }

    /// Bind to this connection before showing the picker. A reconnect must
    /// use a new token so it cannot revive an older pending operation.
    pub(crate) fn with_liveness(mut self, active: Rc<Cell<bool>>) -> Self {
        self.active = active;
        self
    }

    // Evaluate this after the final property read, immediately before writes.
    // The ABI checks the same token again after resolving the member ID.
    fn live(&self) -> Result<&Cell<bool>, Blocked> {
        self.active
            .get()
            .then_some(self.active.as_ref())
            .ok_or(Blocked::Disconnected)
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    fn selection(&self) -> Result<T, Blocked> {
        self.live()?;
        Self::check_host(&self.app)?;
        self.doc.same_instance(&self.app.child("ActiveDocument")?)?;
        self.window
            .same_instance(&self.app.child("ActiveWindow")?)?;
        self.doc.same_instance(&self.window.child("Document")?)?;
        let selection = self.app.child("Selection")?;
        self.doc.same_instance(&selection.child("Document")?)?;
        if self.doc.name()? != self.name {
            return Err(Blocked::DocumentChanged);
        }
        if selection.integer("Type")? != INSERTION {
            return Err(Blocked::Selection);
        }
        if selection.integer("StoryType")? != MAIN {
            return Err(Blocked::OutsideBody);
        }
        // wdInBibliography, wdInCitation, wdInFieldCode, wdInFieldResult, wdInContentControl
        for info in [42, 43, 44, 45, 46] {
            if selection.inside(info)? {
                return Err(Blocked::UnsupportedFields);
            }
        }
        self.live()?;
        Ok(selection)
    }

    fn sources(&self) -> Result<T, Blocked> {
        Ok(self.doc.child("Bibliography")?.child("Sources")?)
    }

    fn scan(&self) -> Result<Scan<T>, Blocked> {
        let selection = self.selection()?;
        let mut result = Scan {
            data: Snapshot {
                document_id: self.id.clone(),
                revision: 0,
                start: selection.position("Start")?,
                end: selection.position("End")?,
                main_body: true,
                read_only: self.doc.flag("ReadOnly")?,
                protected: self.doc.integer("ProtectionType")? != NO_PROTECTION,
                tracked_changes: self.doc.flag("TrackRevisions")?
                    || self.doc.child("Revisions")?.position("Count")? != 0,
                cwyw: false,
                other_bibliography: false,
                unsupported_fields: self.doc.child("ContentControls")?.position("Count")? != 0,
                sources: vec![],
                citations: vec![],
                bibliographies: 0,
            },
            xml: vec![],
            fields: vec![],
            bibliography: None,
        };
        let mut revision = DefaultHasher::new();
        self.doc
            .child("Bibliography")?
            .text("BibliographyStyle")?
            .hash(&mut revision);
        let stories = self.doc.child("StoryRanges")?;
        let roots = stories.stories()?;
        if roots.len() != stories.position("Count")? as usize {
            return Err(Blocked::Disconnected);
        }
        let mut main = 0;
        // A corrupt NextStoryRange cycle must not loop forever.
        let mut budget = 65_536;
        for root in roots {
            let mut next = Some(root);
            while let Some(story) = next {
                if budget == 0 {
                    return Err(Blocked::UnsupportedFields);
                }
                budget -= 1;
                main += u32::from(story.integer("StoryType")? == MAIN);
                result.read_story(&story, &mut revision)?;
                next = story.next_story()?;
            }
        }
        if main != 1 {
            return Err(Blocked::Disconnected);
        }
        result.data.revision = revision.finish();
        let cited = result
            .data
            .citations
            .iter()
            .map(|(_, tag)| tag.to_ascii_lowercase())
            .collect::<HashSet<_>>();
        let sources = self.sources()?;
        for index in 1..=sources.position("Count")? {
            let source = sources.item(index)?;
            let raw = source.text("XML")?;
            let parsed = xml::parse_source(&raw)?;
            if source.flag("Cited")? != cited.contains(&parsed.tag.to_ascii_lowercase()) {
                result.data.unsupported_fields = true
            }
            result.data.sources.push(parsed);
            result.xml.push(raw);
        }
        let current = self.selection()?;
        if current.position("Start")? != result.data.start
            || current.position("End")? != result.data.end
        {
            return Err(Blocked::CursorMoved);
        }
        self.live()?;
        Ok(result)
    }

    fn inspect(&self) -> Result<Scan<T>, Blocked> {
        self.last.set(None);
        self.added.set(None);
        self.scan()
    }

    /// Read counts after a partial correction without resolving source
    /// history. This never arms a write or resumes an interrupted edit.
    pub(crate) fn recovery_snapshot(&self) -> Result<Snapshot, Blocked> {
        Ok(self.inspect()?.data)
    }

    pub(crate) fn snapshot(&self) -> Result<Snapshot, Blocked> {
        let scan = self.inspect()?;
        let model = scan.resolve()?;
        self.last.set(Some(scan.data));
        Ok(model)
    }

    fn checked(&self) -> Result<Scan<T>, Blocked> {
        let previous = self.last.take().ok_or(Blocked::DocumentChanged)?;
        let scan = self.scan()?;
        scan.data.check_access()?;
        if previous != scan.data {
            return Err(Blocked::DocumentChanged);
        }
        Ok(scan)
    }

    pub(crate) fn source_xml(&self, tag: &str) -> Result<String, Blocked> {
        let scan = self.checked()?;
        let raw = scan
            .data
            .sources
            .iter()
            .zip(scan.xml)
            .find(|(s, _)| s.tag == tag)
            .map(|(_, s)| s);
        self.last.set(Some(scan.data));
        raw.ok_or(Blocked::MissingSource)
    }

    fn insert(&self, before: &Snapshot, at: u32, kind: i32, tag: &str) -> Result<(), Blocked> {
        let range = self.selection()?.child("Range")?;
        if range.position("Start")? != at
            || range.position("End")? != at
            || range.integer("StoryType")? != MAIN
        {
            return Err(Blocked::CursorMoved);
        }
        let added = self
            .doc
            .child("Fields")?
            .add_field(&range, kind, tag, self.live()?)?;
        self.live()?;
        let text = added.child("Code")?.text("Text")?;
        let actual = classify(added.integer("Type")?, &text, true)?;
        let expected = if kind == CITATION {
            Field::Citation(tag)
        } else {
            Field::Bibliography
        };
        if actual != expected {
            return Err(Blocked::DocumentChanged);
        }
        let after = self.scan()?.data;
        after.check_access()?;
        let mut expected_tags = before
            .citations
            .iter()
            .map(|(_, s)| s.as_str())
            .collect::<Vec<_>>();
        if kind == CITATION {
            let position = before.citations.partition_point(|(p, _)| *p < at);
            if after.citations.get(position).map(|(p, _)| *p) != Some(at) {
                return Err(Blocked::DocumentChanged);
            }
            expected_tags.insert(position, tag);
        }
        if after.sources != before.sources
            || after.bibliographies != before.bibliographies + u32::from(kind == BIBLIOGRAPHY)
            || !after
                .citations
                .iter()
                .map(|(_, s)| s.as_str())
                .eq(expected_tags)
        {
            return Err(Blocked::DocumentChanged);
        }
        if kind == CITATION {
            self.last.set(Some(after));
        }
        Ok(())
    }

    pub(crate) fn apply(&self, step: &Step, xml: Option<&str>) -> Result<(), Blocked> {
        let scan = self.checked()?;
        self.added.set(None);
        let current = scan.resolve()?;
        match step {
            Step::AddSource { tag, record } => {
                let raw = xml.ok_or(Blocked::MissingSource)?;
                let parsed = xml::parse_source(raw)?;
                if parsed.tag != *tag
                    || !valid_tag(tag)
                    || parsed.managed.as_ref() != Some(record)
                    || parsed.fingerprint != record.fingerprint
                    || current
                        .sources
                        .iter()
                        .any(|s| s.tag.eq_ignore_ascii_case(tag))
                {
                    return Err(Blocked::AmbiguousSource);
                }
                scan.preflight(&current, &parsed, raw)?;
                self.sources()?.add_source(raw, self.live()?)?;
                // A newly superseding source is not yet eligible for history
                // resolution until the old citations have been retargeted.
                let post = self.scan()?.data;
                let mut prior = post.clone();
                let index = prior
                    .sources
                    .iter()
                    .position(|s| s == &parsed)
                    .ok_or(Blocked::SourceChanged)?;
                prior.sources.remove(index);
                if prior != scan.data {
                    return Err(Blocked::DocumentChanged);
                }
                self.added.set(Some(tag.clone()));
                self.last.set(Some(post));
            }
            Step::InsertCitation { at, tag } => {
                if !valid_tag(tag)
                    || !current
                        .sources
                        .iter()
                        .any(|s| s.tag == *tag && s.managed.is_some())
                {
                    return Err(Blocked::MissingSource);
                }
                self.insert(&scan.data, *at, CITATION, tag)?;
            }
            Step::AddBibliography { at } => {
                if current.bibliographies != 0 {
                    return Err(Blocked::MultipleBibliographies);
                }
                self.insert(&scan.data, *at, BIBLIOGRAPHY, "")?;
            }
            Step::UpdateBibliography => {
                let (field, code, start) = scan.bibliography.ok_or(Blocked::MissingBibliography)?;
                self.verify_field(&field, &code, start, BIBLIOGRAPHY)?;
                field.update(self.live()?)?;
                // A successful HRESULT does not exclude a reentrant document
                // switch or replacement. Only the rendered result may grow.
                let after = self.scan()?;
                after.data.check_access()?;
                let (current, _, _) = after.bibliography.ok_or(Blocked::MissingBibliography)?;
                field.same_instance(&current)?;
                self.verify_field(&current, &code, start, BIBLIOGRAPHY)?;
            }
            Step::UpdateCitations { tag } => {
                for ((field, code), (start, _)) in
                    scan.fields.into_iter().zip(scan.data.citations).rev()
                {
                    if citation_tag(&code)? == tag {
                        self.verify_field(&field, &code, start, CITATION)?;
                        field.update(self.live()?)?;
                    }
                }
                self.last.set(Some(self.scan()?.data));
            }
            Step::ReplaceSource { .. } => return Err(Blocked::UnsupportedFields),
        }
        Ok(())
    }

    fn verify_field(&self, field: &T, code: &str, start: u32, kind: i32) -> Result<T, Blocked> {
        self.selection()?;
        let range = field.child("Code")?;
        if field.integer("Type")? != kind
            || field.flag("Locked")?
            || range.position("Start")?.checked_sub(1) != Some(start)
            || range.text("Text")? != code
            || range.integer("StoryType")? != MAIN
        {
            return Err(Blocked::DocumentChanged);
        }
        self.doc.same_instance(&range.child("Document")?)?;
        self.live()?;
        Ok(range)
    }

    pub(crate) fn retarget(&self, old: &str, new: &str) -> Result<(), Blocked> {
        let scan = self.checked()?;
        if self.added.take().as_deref() != Some(new) || old == new {
            return Err(Blocked::SourceChanged);
        }
        let lookup = |tag: &str| {
            scan.data
                .sources
                .iter()
                .find(|s| s.tag == tag)
                .and_then(|s| s.managed.as_ref())
                .ok_or(Blocked::MissingSource)
        };
        let before = lookup(old)?;
        let after = lookup(new)?;
        if before.library_id != after.library_id || before.reference_id != after.reference_id {
            return Err(Blocked::SourceChanged);
        }
        let mut expected = scan.data.citations.clone();
        for (_, tag) in &mut expected {
            if tag == old {
                new.clone_into(tag)
            }
        }
        let mut verified = scan.data.sources.clone();
        xml::resolve_history(&mut verified, &scan.xml, &expected)?;
        if verified.iter().any(|s| s.tag == old && s.managed.is_some()) {
            return Err(Blocked::SourceChanged);
        }
        for ((field, code), (start, _)) in scan.fields.iter().zip(&scan.data.citations).rev() {
            if citation_tag(code)? == old {
                let replacement = replace_tag(code, old, new)?;
                self.verify_field(field, code, *start, CITATION)?
                    .set_text(&replacement, self.live()?)?;
                self.verify_field(field, &replacement, *start, CITATION)?;
                field.update(self.live()?)?;
            }
        }
        let post = self.snapshot()?;
        post.check_access()?;
        if !post
            .citations
            .iter()
            .map(|(_, tag)| tag)
            .eq(expected.iter().map(|(_, tag)| tag))
        {
            return Err(Blocked::DocumentChanged);
        }
        Ok(())
    }
}
