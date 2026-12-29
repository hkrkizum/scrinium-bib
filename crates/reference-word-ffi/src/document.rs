//! Document-local Word edits. Automation supplies typed reads and a narrow
//! set of writes. No Office pointer, field text or document name leaves the STA.

use crate::{InspectionError as Failure, inspection::Properties};
use reference_word::{Blocked, Snapshot, Source, Step, field::Citation, protocol::Cluster, xml};
use std::{
    cell::{Cell, OnceCell, RefCell},
    collections::{HashMap, HashSet, hash_map::DefaultHasher},
    hash::{Hash, Hasher},
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

mod duplicates;
pub(crate) use self::duplicates::Duplicate;

#[cfg(test)]
mod tests;

const CITATION: i32 = 96;
const BIBLIOGRAPHY: i32 = 97;
const MAIN: i32 = 1;
const INSERTION: i32 = 1;
const NO_PROTECTION: i32 = -1;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Context {
    Insert,
    Citation,
    // Word can leave a field selected after Fields.Add. Never use this
    // selection as the target of a new operation.
    Readback,
}

#[derive(Debug, PartialEq)]
enum Field {
    Citation(Citation),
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

fn classify(kind: i32, code: &str, main: bool) -> Result<Field, Blocked> {
    let mut parts = code.split_whitespace();
    let first = parts
        .next()
        .ok_or(Blocked::UnsupportedFields)?
        .to_ascii_uppercase();
    match (kind, first.as_str()) {
        (CITATION, "CITATION") if main => Ok(Field::Citation(Citation::parse(code)?)),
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
    fn delete_source(&self, live: &Cell<bool>) -> Result<(), Failure>;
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

struct NativeCitation<T> {
    field: T,
    start: u32,
    code: String,
    citation: Citation,
}

struct Scan<T> {
    data: Snapshot,
    xml: Vec<String>,
    fields: Vec<NativeCitation<T>>,
    selected: Option<usize>,
    bibliography: Option<(T, String, u32)>,
    // Main-story field positions independently verified against Word's SDTs.
    wrapped: HashSet<u32>,
    issue: Option<&'static str>,
}

impl<T: Automation> Scan<T> {
    fn reject(&mut self, key: &'static str) {
        self.data.unsupported_fields = true;
        self.issue.get_or_insert(key);
    }

    fn read_controls(
        &mut self,
        story: &T,
        controls: &T,
        count: u32,
        revision: &mut DefaultHasher,
    ) -> Result<(), Blocked> {
        if count as usize > self.fields.len() + usize::from(self.bibliography.is_some()) {
            self.reject("ControlCount");
            return Ok(());
        }
        let mut pairs = Vec::new();
        let mut starts = HashSet::new();
        for i in 1..=count {
            let control = controls.item(i)?;
            if control.flag("LockContents")? || control.flag("LockContentControl")? {
                self.reject("ControlLocked");
                return Ok(());
            }
            let range = control.child("Range")?;
            let fields = range.child("Fields")?;
            if range.integer("StoryType")? != MAIN || fields.position("Count")? != 1 {
                self.reject("ControlRange");
                return Ok(());
            }
            let code = fields.item(1)?.child("Code")?;
            let Some(start) = code.position("Start")?.checked_sub(1) else {
                self.reject("ControlRange");
                return Ok(());
            };
            let live = self
                .fields
                .binary_search_by_key(&start, |f| f.start)
                .ok()
                .map(|index| &self.fields[index].code)
                .or_else(|| {
                    self.bibliography
                        .as_ref()
                        .filter(|(_, _, at)| *at == start)
                        .map(|(_, text, _)| text)
                });
            let text = code.text("Text")?;
            if live != Some(&text) || !starts.insert(start) {
                self.reject("ControlRange");
                return Ok(());
            }
            let id = control.text("ID")?;
            (start, &id).hash(revision);
            pairs.push((id, text));
        }
        if !reference_word::native_controls::verify(&story.text("WordOpenXML")?, &pairs) {
            self.reject("ControlXml");
            return Ok(());
        }
        self.wrapped = starts;
        Ok(())
    }

    fn read_story(
        &mut self,
        story: &T,
        revision: &mut DefaultHasher,
        pdf_only: bool,
    ) -> Result<(), Blocked> {
        let kind = story.integer("StoryType")?;
        kind.hash(revision);
        story.position("Start")?.hash(revision);
        story.position("End")?.hash(revision);
        story.text("Text")?.hash(revision);
        self.data.tracked_changes |= story.child("Revisions")?.position("Count")? != 0;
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
                self.reject("NestedField");
            }
            let classified = classify(ty, &text, kind == MAIN);
            if matches!(classified, Ok(Field::Citation(_) | Field::Bibliography)) {
                let locked = field.flag("Locked")?;
                locked.hash(revision);
                if locked && !pdf_only {
                    self.reject("FieldLocked");
                }
            }
            match classified {
                Ok(Field::Citation(citation)) => {
                    if self.fields.last().is_some_and(|prior| prior.start >= start) {
                        return Err(Blocked::UnsupportedFields);
                    }
                    self.data
                        .citations
                        .extend(citation.tags.iter().map(|tag| (start, tag.clone())));
                    self.fields.push(NativeCitation {
                        field,
                        start,
                        code: text,
                        citation,
                    });
                }
                Ok(Field::Bibliography) => {
                    self.data.bibliographies += 1;
                    self.bibliography = Some((field, text, start));
                }
                Ok(Field::Unrelated) => (),
                Err(Blocked::Cwyw) => self.data.cwyw = true,
                Err(Blocked::OtherBibliography) => self.data.other_bibliography = true,
                Err(_) => self.reject("FieldCode"),
            }
        }
        let controls = story.child("ContentControls")?;
        let count = controls.position("Count")?;
        if count != 0 {
            if kind == MAIN {
                self.read_controls(story, &controls, count, revision)?;
            } else {
                self.reject("ControlStory");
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

// Only created after Fields.Add returned a field. This contains no action
// to run and can only be consumed for one more comparison on the same STA.
struct Insertion<T> {
    before: Scan<T>,
    at: u32,
    citation: Option<Citation>,
    added: T,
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
    read_later: RefCell<Option<Insertion<T>>>,
    issue: Cell<Option<&'static str>>,
    active: Rc<Cell<bool>>,
    focus: Option<OnceCell<T>>,
    pdf_only: bool,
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
            read_later: RefCell::default(),
            issue: Cell::default(),
            active: Rc::new(Cell::new(true)),
            focus: None,
            pdf_only: false,
        };
        // The command selects insertion or inspection immediately after capture.
        target.current_selection(Context::Citation)?;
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

    /// Limit this command to the single native citation at the caret.
    pub(crate) fn at_citation(mut self) -> Self {
        self.focus = Some(OnceCell::new());
        self
    }

    /// Read a verified citation even in a locked CSL copy. This target
    /// cannot modify Word, including after an external field unlock.
    pub(crate) fn for_pdf(mut self) -> Self {
        self.pdf_only = true;
        self.at_citation()
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn editing(&self) -> bool {
        self.focus.is_some()
    }

    fn context(&self) -> Context {
        if self.editing() {
            Context::Citation
        } else {
            Context::Insert
        }
    }

    fn selection(&self) -> Result<T, Blocked> {
        self.current_selection(self.context())
    }

    fn current_selection(&self, context: Context) -> Result<T, Blocked> {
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
        if selection.integer("StoryType")? != MAIN {
            return Err(Blocked::OutsideBody);
        }
        if context == Context::Readback {
            self.live()?;
            return Ok(selection);
        }
        if selection.integer("Type")? != INSERTION {
            return Err(Blocked::Selection);
        }
        // wdInBibliography, wdInCitation, wdInFieldCode, wdInFieldResult, wdInContentControl
        for info in [42, 43, 44, 45, 46] {
            if (context == Context::Insert || info == 42) && selection.inside(info)? {
                self.issue.set(Some("CaretInField"));
                return Err(Blocked::UnsupportedFields);
            }
        }
        self.live()?;
        Ok(selection)
    }

    // Use both Word's context flags and the measured code/result ranges.
    // A raw caret offset or a matching tag cannot disambiguate repeated cites.
    fn locate(&self, scan: &Scan<T>, selection: &T) -> Result<Option<usize>, Blocked> {
        let Some(identity) = &self.focus else {
            return Ok(None);
        };
        let code = selection.inside(44)?;
        let result = selection.inside(45)?;
        if code && result || !code && !result && !selection.inside(43)? {
            return Err(Blocked::UnsupportedFields);
        }
        let at = scan.data.start;
        let mut selected = None;
        for (i, entry) in scan.fields.iter().enumerate() {
            if entry.start >= at {
                continue;
            }
            for (key, allowed) in [("Code", !result), ("Result", !code)] {
                if !allowed {
                    continue;
                }
                let range = entry.field.child(key)?;
                if range.position("Start")? <= at && at <= range.position("End")? {
                    if range.integer("StoryType")? != MAIN || selected.replace(i).is_some() {
                        return Err(Blocked::UnsupportedFields);
                    }
                    self.doc.same_instance(&range.child("Document")?)?;
                }
            }
        }
        let index = selected.ok_or(Blocked::UnsupportedFields)?;
        if selection.inside(46)? && !self.verified_wrapper(scan, scan.fields[index].start)? {
            return Err(Blocked::UnsupportedFields);
        }
        let field = &scan.fields[index].field;
        // The first successful inspection pins the COM identity across the picker.
        identity
            .get_or_init(|| field.clone())
            .same_instance(field)?;
        Ok(Some(index))
    }

    fn sources(&self) -> Result<T, Blocked> {
        Ok(self.doc.child("Bibliography")?.child("Sources")?)
    }

    fn verified_wrapper(&self, scan: &Scan<T>, start: u32) -> Result<bool, Blocked> {
        if !scan.wrapped.is_empty() || scan.data.unsupported_fields {
            return Ok(scan.wrapped.contains(&start));
        }
        // Some native wrappers may not appear in ContentControls. Never
        // infer a wrapper just from an offset or from wdInContentControl.
        let mut codes: Vec<_> = scan.fields.iter().map(|f| f.code.as_str()).collect();
        if let Some((_, code, at)) = &scan.bibliography {
            let index = scan.fields.partition_point(|f| f.start < *at);
            codes.insert(index, code);
        }
        let xml = self.doc.child("Content")?.text("WordOpenXML")?;
        let current = self.current_selection(Context::Readback)?;
        if current.position("Start")? != scan.data.start
            || current.position("End")? != scan.data.end
        {
            return Err(Blocked::CursorMoved);
        }
        self.live()?;
        Ok(reference_word::native_controls::verify_implicit(
            &xml, &codes,
        ))
    }

    // Source.Cited can stay false after Word has already inserted a live
    // CITATION field. Trust that field only for an exact, unmodified binding.
    // The reverse mismatch could hide a citation and must still stop edits.
    fn read_sources(&self, scan: &mut Scan<T>) -> Result<(), Blocked> {
        let mut occurrences = HashMap::<String, Vec<&str>>::new();
        for (_, tag) in &scan.data.citations {
            occurrences
                .entry(tag.to_ascii_lowercase())
                .or_default()
                .push(tag);
        }
        let mut seen = HashSet::new();
        let mut duplicate = false;
        let mut stale = false;
        let mut unverified = false;
        let mut missing = false;
        let sources = self.sources()?;
        for index in 1..=sources.position("Count")? {
            let source = sources.item(index)?;
            let raw = source.text("XML")?;
            let parsed = xml::parse_source(&raw)?;
            let key = parsed.tag.to_ascii_lowercase();
            match (source.flag("Cited")?, occurrences.get(&key)) {
                (true, None) => missing = true,
                (false, Some(tags)) => {
                    stale = true;
                    unverified |= tags.iter().any(|tag| *tag != parsed.tag)
                        || parsed
                            .managed
                            .as_ref()
                            .is_none_or(|record| record.fingerprint != parsed.fingerprint);
                }
                _ => (),
            }
            duplicate |= !seen.insert(key);
            scan.data.sources.push(parsed);
            scan.xml.push(raw);
        }
        if unverified || (stale && duplicate) {
            scan.reject("UnverifiedCitation");
        } else if missing {
            scan.reject("CitedMismatch");
        }
        Ok(())
    }

    fn read_document(&self, context: Context) -> Result<(Scan<T>, T), Blocked> {
        self.issue.set(None);
        let selection = self.current_selection(context)?;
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
                unsupported_fields: false,
                sources: vec![],
                citations: vec![],
                bibliographies: 0,
            },
            xml: vec![],
            fields: vec![],
            selected: None,
            bibliography: None,
            wrapped: HashSet::new(),
            issue: None,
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
                result.read_story(&story, &mut revision, self.pdf_only)?;
                next = story.next_story()?;
            }
        }
        if main != 1 {
            return Err(Blocked::Disconnected);
        }
        if self.doc.child("ContentControls")?.position("Count")? as usize != result.wrapped.len() {
            result.reject("ControlCount");
        }
        result.data.revision = revision.finish();
        self.read_sources(&mut result)?;
        let current = self.current_selection(context)?;
        if current.position("Start")? != result.data.start
            || current.position("End")? != result.data.end
        {
            return Err(Blocked::CursorMoved);
        }
        self.live()?;
        self.issue.set(result.issue);
        Ok((result, current))
    }

    fn scan(&self) -> Result<Scan<T>, Blocked> {
        let (mut result, current) = self.read_document(self.context())?;
        result.selected = self.locate(&result, &current)?;
        if self.editing()
            && (current.position("Start")? != result.data.start
                || current.position("End")? != result.data.end)
        {
            return Err(Blocked::CursorMoved);
        }
        self.live()?;
        Ok(result)
    }

    fn disarm(&self) {
        self.last.set(None);
        self.added.set(None);
        self.read_later.take();
    }

    /// Read counts in the original document and window even if an interrupted
    /// edit changed the field identity, moved the caret or left partial source
    /// history. Do not rebind the field, arm a write or resume the operation.
    pub(crate) fn recovery_snapshot(&self) -> Result<Snapshot, Blocked> {
        self.disarm();
        let (scan, _) = self.read_document(Context::Readback)?;
        Ok(scan.data)
    }

    fn readback(&self) -> Result<Scan<T>, Blocked> {
        let (scan, _) = self.read_document(Context::Readback)?;
        scan.data.check_readback()?;
        Ok(scan)
    }

    pub(crate) fn snapshot(&self) -> Result<Snapshot, Blocked> {
        self.disarm();
        let scan = self.scan()?;
        let model = scan.resolve()?;
        self.last.set(Some(scan.data));
        Ok(model)
    }

    fn checked(&self) -> Result<Scan<T>, Blocked> {
        if self.pdf_only {
            return Err(Blocked::ReadOnly);
        }
        self.checked_read()
    }

    fn checked_read(&self) -> Result<Scan<T>, Blocked> {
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

    /// Read the ordered works and field-level switches at the verified cursor.
    pub(crate) fn cluster(&self, expected: &Snapshot) -> Result<Cluster, Blocked> {
        let scan = self.checked_read()?;
        let model = scan.resolve()?;
        if &model != expected {
            return Err(Blocked::DocumentChanged);
        }
        let index = scan.selected.ok_or(Blocked::UnsupportedFields)?;
        let citation = &scan.fields[index].citation;
        let mut works = Vec::new();
        for tag in &citation.tags {
            let mut matches = model
                .sources
                .iter()
                .zip(&scan.xml)
                .filter(|(s, _)| s.tag.eq_ignore_ascii_case(tag));
            let (source, raw) = matches.next().ok_or(Blocked::MissingSource)?;
            if matches.next().is_some() || *tag != source.tag {
                return Err(Blocked::AmbiguousSource);
            }
            let owned = source.managed.as_ref().ok_or(Blocked::MissingSource)?;
            if model
                .sources
                .iter()
                .filter_map(|s| s.managed.as_ref())
                .filter(|r| {
                    r.library_id == owned.library_id && r.reference_id == owned.reference_id
                })
                .count()
                != 1
            {
                return Err(Blocked::AmbiguousSource);
            }
            let work = xml::work(raw)?;
            if owned.fingerprint != source.fingerprint || *owned != work.record() {
                return Err(Blocked::SourceChanged);
            }
            works.push(work);
        }
        let cluster = Cluster {
            works,
            options: citation.options.clone(),
        };
        cluster.validate().map_err(|_| Blocked::UnsupportedFields)?;
        self.last.set(Some(scan.data));
        Ok(cluster)
    }

    fn insert(&self, before: Scan<T>, at: u32, citation: Option<&Citation>) -> Result<(), Blocked> {
        if self.focus.is_some() {
            return Err(Blocked::UnsupportedFields);
        }
        let kind = if citation.is_some() {
            CITATION
        } else {
            BIBLIOGRAPHY
        };
        let arguments = citation.map(Citation::arguments).unwrap_or_default();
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
            .add_field(&range, kind, &arguments, self.live()?)?;
        self.live()?;
        let attempt = Insertion {
            before,
            at,
            citation: citation.cloned(),
            added,
        };
        match self.verify_insert(&attempt) {
            Ok(after) => {
                if citation.is_some() {
                    self.last.set(Some(after));
                }
                Ok(())
            }
            Err(reason) => {
                // Only an insertion with no further writes can be confirmed
                // asynchronously. Never resume a partially executed plan.
                if citation.is_some()
                    && attempt.before.data.bibliographies == 0
                    && reason == Blocked::UnsupportedFields
                    && self.diagnostic() == Some("CitedMismatch")
                {
                    self.read_later.replace(Some(attempt));
                }
                Err(reason)
            }
        }
    }

    fn verify_insert(&self, attempt: &Insertion<T>) -> Result<Snapshot, Blocked> {
        let Insertion {
            before,
            at,
            citation,
            added,
        } = attempt;
        let at = *at;
        self.current_selection(Context::Readback)?;
        let range = added.child("Code")?;
        let text = range.text("Text")?;
        let actual = classify(added.integer("Type")?, &text, true)
            .inspect_err(|_| self.issue.set(Some("FieldCode")))?;
        match (citation, &actual) {
            (Some(expected), Field::Citation(observed))
                if observed.tags == expected.tags && observed.options == expected.options => {}
            (None, Field::Bibliography) => (),
            _ => return Err(Blocked::DocumentChanged),
        }
        let returned_start = if citation.is_some() {
            self.doc.same_instance(&range.child("Document")?)?;
            if range.integer("StoryType")? != MAIN {
                return Err(Blocked::OutsideBody);
            }
            range.position("Start")?.checked_sub(1)
        } else {
            None
        };
        let mut after = self.readback()?;
        if let Some(expected) = citation {
            let position = before.fields.partition_point(|f| f.start < at);
            let inserted = after.fields.get(position).ok_or_else(|| {
                self.issue.set(Some("InsertedField"));
                Blocked::DocumentChanged
            })?;
            // A native wrapper can occupy the character before the field.
            let at_wrapper = at.checked_add(1) == Some(inserted.start)
                && self.verified_wrapper(&after, inserted.start)?;
            // Word may supply locale or formatting switches during layout.
            // Both reads must still match all user-selected tags and options.
            if returned_start != Some(inserted.start)
                || (inserted.start != at && !at_wrapper)
                || inserted.citation.tags != expected.tags
                || inserted.citation.options != expected.options
            {
                self.issue.set(Some("InsertedField"));
                return Err(Blocked::DocumentChanged);
            }
            after.fields.remove(position);
        }
        if after.data.sources != before.data.sources
            || after.data.bibliographies
                != before.data.bibliographies + u32::from(citation.is_none())
            || !before
                .fields
                .iter()
                .map(|f| &f.code)
                .eq(after.fields.iter().map(|f| &f.code))
        {
            return Err(Blocked::DocumentChanged);
        }
        Ok(after.data)
    }

    pub(crate) fn awaiting_readback(&self) -> bool {
        self.read_later.borrow().is_some()
    }

    pub(crate) fn diagnostic(&self) -> Option<&'static str> {
        self.issue.get()
    }

    pub(crate) fn recheck_insert(&self) -> Result<(), Blocked> {
        let attempt = self.read_later.take().ok_or(Blocked::DocumentChanged)?;
        self.verify_insert(&attempt).map(|_| ())
    }

    pub(crate) fn cite(&self, citation: &Citation) -> Result<(), Blocked> {
        let scan = self.checked()?;
        let model = scan.resolve()?;
        if citation.tags.iter().any(|tag| {
            !model
                .sources
                .iter()
                .any(|s| s.tag == *tag && s.managed.is_some())
        }) {
            return Err(Blocked::MissingSource);
        }
        if !self.editing() {
            return self.insert(scan, model.start, Some(citation));
        }
        let index = scan.selected.ok_or(Blocked::UnsupportedFields)?;
        let entry = &scan.fields[index];
        let replacement = entry
            .citation
            .edit(citation.tags.clone(), citation.options.clone())?;
        self.rewrite(entry, &replacement, Some(model.start))?;
        let after = self.scan()?;
        after.data.check_access()?;
        if after.selected != Some(index)
            || after.data.sources != scan.data.sources
            || after.data.bibliographies != scan.data.bibliographies
            || !scan
                .fields
                .iter()
                .enumerate()
                .map(|(i, f)| if i == index { &replacement } else { &f.code })
                .eq(after.fields.iter().map(|f| &f.code))
        {
            return Err(Blocked::DocumentChanged);
        }
        self.last.set(Some(after.data));
        Ok(())
    }

    fn rewrite(
        &self,
        entry: &NativeCitation<T>,
        replacement: &str,
        caret: Option<u32>,
    ) -> Result<(), Blocked> {
        let range = self.verify_field(&entry.field, &entry.code, entry.start, CITATION)?;
        if let Some(expected) = caret {
            // The final property reads can pump Word's STA and move Selection.
            let selection = self.selection()?;
            if selection.position("Start")? != expected || selection.position("End")? != expected {
                return Err(Blocked::CursorMoved);
            }
        }
        range.set_text(replacement, self.live()?)?;
        self.verify_field(&entry.field, replacement, entry.start, CITATION)?;
        entry.field.update(self.live()?)?;
        self.verify_field(&entry.field, replacement, entry.start, CITATION)?;
        Ok(())
    }

    /// One update per physical field, even when it contains several works.
    pub(crate) fn refresh_citations(&self) -> Result<(), Blocked> {
        let scan = self.checked()?;
        let current = scan.resolve()?;
        let managed = current
            .sources
            .iter()
            .filter(|s| s.managed.is_some())
            .map(|s| s.tag.as_str())
            .collect::<HashSet<_>>();
        for entry in scan.fields.iter().rev() {
            if entry
                .citation
                .tags
                .iter()
                .all(|tag| managed.contains(tag.as_str()))
            {
                self.verify_field(&entry.field, &entry.code, entry.start, CITATION)?;
                entry.field.update(self.live()?)?;
            }
        }
        let post = self.scan()?;
        post.data.check_access()?;
        if post.data.sources != scan.data.sources
            || post.data.bibliographies != scan.data.bibliographies
            || !scan
                .fields
                .iter()
                .map(|e| &e.code)
                .eq(post.fields.iter().map(|e| &e.code))
        {
            return Err(Blocked::DocumentChanged);
        }
        self.last.set(Some(post.data));
        Ok(())
    }

    pub(crate) fn apply(&self, step: &Step, xml: Option<&str>) -> Result<(), Blocked> {
        // The only allowed continuation after insertion updates a verified
        // existing bibliography, never the selection that Word left behind.
        let scan = if matches!(step, Step::UpdateBibliography) && !self.pdf_only {
            let previous = self.last.take().ok_or(Blocked::DocumentChanged)?;
            let scan = self.readback()?;
            if scan.data != previous {
                return Err(Blocked::DocumentChanged);
            }
            scan
        } else {
            self.checked()?
        };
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
                self.insert(
                    scan,
                    *at,
                    Some(&Citation::new(vec![tag.clone()], Default::default())?),
                )?;
            }
            Step::AddBibliography { at } => {
                if current.bibliographies != 0 {
                    return Err(Blocked::MultipleBibliographies);
                }
                self.insert(scan, *at, None)?;
            }
            Step::UpdateBibliography => {
                let (field, code, start) = scan.bibliography.ok_or(Blocked::MissingBibliography)?;
                self.verify_field(&field, &code, start, BIBLIOGRAPHY)?;
                field.update(self.live()?)?;
                // A successful HRESULT does not exclude a reentrant document
                // switch or replacement. Only the rendered result may grow.
                let after = self.readback()?;
                if after.data.sources != scan.data.sources
                    || !scan
                        .fields
                        .iter()
                        .map(|f| &f.code)
                        .eq(after.fields.iter().map(|f| &f.code))
                {
                    return Err(Blocked::DocumentChanged);
                }
                let (current, _, _) = after.bibliography.ok_or(Blocked::MissingBibliography)?;
                field.same_instance(&current)?;
                self.verify_field(&current, &code, start, BIBLIOGRAPHY)?;
            }
            Step::UpdateCitations { tag } => {
                for entry in scan.fields.iter().rev() {
                    if entry.citation.tags.contains(tag) {
                        self.verify_field(&entry.field, &entry.code, entry.start, CITATION)?;
                        entry.field.update(self.live()?)?;
                    }
                }
                self.last.set(Some(self.scan()?.data));
            }
            Step::ReplaceSource { .. } => return Err(Blocked::UnsupportedFields),
        }
        Ok(())
    }

    fn verify_field(&self, field: &T, code: &str, start: u32, kind: i32) -> Result<T, Blocked> {
        if kind == BIBLIOGRAPHY {
            self.current_selection(Context::Readback)?;
        } else {
            self.selection()?;
        }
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
        for entry in scan.fields.iter().rev() {
            if entry.citation.tags.iter().any(|tag| tag == old) {
                self.rewrite(entry, &Citation::replace_in(&entry.code, old, new)?, None)?;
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
