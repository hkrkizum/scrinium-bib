//! Plan native Word field edits without touching Office, storage or the filesystem.
//! The adapter owns source XML, document-local bindings and all COM calls.
//! Never execute a plan twice, even if a call returns an ambiguous result.

pub mod field;
pub mod native_controls;
pub mod protocol;
pub mod xml;

use reference_domain::{ReferenceId, citation_sites};
use std::collections::{HashMap, HashSet};

#[cfg(test)]
mod tests;

/// A library-scoped work and the exact version of its Word metadata.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Record {
    /// Stable identity of the originating library.
    pub library_id: String,
    /// Internal identifier, independent of citation keys.
    pub reference_id: ReferenceId,
    /// Fingerprint of normalized source metadata, excluding the Word tag.
    pub fingerprint: String,
}

/// One entry from the active document, never the global master list.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Source {
    /// The spelling used by Word.
    pub tag: String,
    /// Last confirmed binding for this document. Never infer ownership from a prefix.
    pub managed: Option<Record>,
    /// Current Word metadata fingerprint, independently read from the source.
    pub fingerprint: String,
}

/// An authoritative read of one document. Incomplete reads must return an error.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Snapshot {
    /// Identity of this open document instance, not a file name.
    pub document_id: String,
    /// Must change when content or layout relevant to this edit changes.
    pub revision: u64,
    /// Word range start in the main story.
    pub start: u32,
    /// Word range end. An insertion point has equal start and end.
    pub end: u32,
    /// A writable story location outside nested fields.
    pub main_body: bool,
    /// Word opened this file read-only.
    pub read_only: bool,
    /// Word protection is active.
    pub protected: bool,
    /// Tracking enabled or unresolved revisions present.
    pub tracked_changes: bool,
    /// An EndNote Cite While You Write field is present.
    pub cwyw: bool,
    /// A bibliography of a different system is present.
    pub other_bibliography: bool,
    /// Unsupported citations, including grouped or non-body fields.
    pub unsupported_fields: bool,
    /// All local sources, including manual and currently uncited entries.
    pub sources: Vec<Source>,
    /// Native citation field starts and tags in document order.
    pub citations: Vec<(u32, String)>,
    /// Number of native bibliography fields.
    pub bibliographies: u32,
}

/// Explicit user intent for one request.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Operation {
    /// Insert one independent CITATION field.
    Insert(Record),
    /// Insert a BIBLIOGRAPHY field here, or refresh an existing one.
    CreateBibliography,
    /// Reconcile an existing bibliography without choosing a new location.
    Refresh,
    /// User approved the difference from the inspected version to this record.
    ApplyCorrection(Record),
}

/// Ordered document-local operations. There is no delete, save or quit operation.
#[derive(Debug, Eq, PartialEq)]
pub enum Step {
    /// Register a new local source and retain its binding.
    AddSource {
        /// New, unoccupied tag.
        tag: String,
        /// Exact metadata version to register.
        record: Record,
    },
    /// Insert an editable native field.
    InsertCitation {
        /// Confirmed cursor position.
        at: u32,
        /// New or existing tag.
        tag: String,
    },
    /// Add the first native bibliography.
    AddBibliography {
        /// Explicitly chosen position.
        at: u32,
    },
    /// Update the sole existing bibliography in place.
    UpdateBibliography,
    /// Apply an approved correction to an owned source and its binding.
    ReplaceSource {
        /// Existing tag.
        tag: String,
        /// Approved replacement version.
        record: Record,
    },
    /// Update only citations associated with the corrected source.
    UpdateCitations {
        /// Exact existing tag.
        tag: String,
    },
}

/// An edit to execute once, serially, on the originating Word thread.
#[derive(Debug, Eq, PartialEq)]
pub struct Plan {
    /// Execute in order. Stop at the first uncertain or failed step.
    pub steps: Vec<Step>,
    /// Expected unique cited tags in first-use order. Word controls display order.
    pub cited_tags: Vec<String>,
}

/// Refusal to write. No error here authorizes a retry.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Blocked {
    /// No running Word instance.
    WordNotRunning,
    /// No active document.
    NoDocument,
    /// Modal dialog or unresponsive host.
    Busy,
    /// Connection lost or inspection incomplete.
    Disconnected,
    /// Document identity, revision or contents differ.
    DocumentChanged,
    /// Cursor differs from the inspected point.
    CursorMoved,
    /// A non-empty selection could be overwritten.
    Selection,
    /// Only independent main-story fields are supported.
    OutsideBody,
    /// Read-only document.
    ReadOnly,
    /// Protected document.
    Protected,
    /// Unresolved revisions or tracking enabled.
    TrackedChanges,
    /// EndNote fields already present.
    Cwyw,
    /// Bibliography from another system.
    OtherBibliography,
    /// Unsupported field structure.
    UnsupportedFields,
    /// No explicit bibliography location yet.
    MissingBibliography,
    /// More than one native bibliography.
    MultipleBibliographies,
    /// Duplicate, malformed or ambiguous mapping.
    AmbiguousSource,
    /// No local source for a citation or proposed correction.
    MissingSource,
    /// Local metadata differs from the last confirmed binding.
    SourceChanged,
    /// Library metadata differs; show a diff before applying.
    ApprovalRequired,
    /// Resolve a prior operation by inspecting its actual results first.
    Reconcile(u64),
    /// Request ID already used, out of order or invalid.
    Replay,
}

/// One serialized request stream for the lifetime of the Word connection.
#[derive(Debug, Default)]
pub struct Session {
    last: u64,
    pending: Option<u64>,
}

impl Session {
    /// Compare the displayed snapshot to a fresh read just before execution.
    /// IDs are positive and strictly increasing within this session.
    pub fn begin(
        &mut self,
        id: u64,
        expected: &Snapshot,
        live: Result<&Snapshot, Blocked>,
        operation: Operation,
    ) -> Result<Plan, Blocked> {
        self.begin_with(id, expected, live, |current| current.plan(operation))
    }

    /// Resolve a complete cluster before allowing any Word write. The returned
    /// tags follow the requested order. The adapter supplies the single field
    /// mutation after adding all new sources and before refreshing the list.
    pub fn begin_cluster(
        &mut self,
        id: u64,
        expected: &Snapshot,
        live: Result<&Snapshot, Blocked>,
        records: Vec<Record>,
        edit: bool,
    ) -> Result<Plan, Blocked> {
        self.begin_with(id, expected, live, |current| {
            if edit && !current.citations.iter().any(|(at, _)| *at <= current.start) {
                return Err(Blocked::MissingSource);
            }
            if !(1..=20).contains(&records.len()) {
                return Err(Blocked::AmbiguousSource);
            }
            let mut sources = Sources::inspect(current)?;
            let mut seen = HashSet::new();
            let library = records[0].library_id.clone();
            let mut steps = vec![];
            let mut cited_tags = vec![];
            for record in records {
                if library != record.library_id || !seen.insert(record.reference_id) {
                    return Err(Blocked::AmbiguousSource);
                }
                let tag = sources.resolve(record, &mut steps)?;
                sources.tags.insert(tag.to_ascii_lowercase());
                cited_tags.push(tag);
            }
            if current.bibliographies == 1 {
                steps.push(Step::UpdateBibliography);
            }
            Ok(Plan { steps, cited_tags })
        })
    }

    fn begin_with(
        &mut self,
        id: u64,
        expected: &Snapshot,
        live: Result<&Snapshot, Blocked>,
        build: impl FnOnce(&Snapshot) -> Result<Plan, Blocked>,
    ) -> Result<Plan, Blocked> {
        if let Some(previous) = self.pending {
            return Err(Blocked::Reconcile(previous));
        }
        if id <= self.last {
            return Err(Blocked::Replay);
        }
        let current = live?;
        current.check_access()?;
        if current.document_id != expected.document_id {
            return Err(Blocked::DocumentChanged);
        }
        if current.start != expected.start {
            return Err(Blocked::CursorMoved);
        }
        if current != expected {
            return Err(Blocked::DocumentChanged);
        }
        let plan = build(current)?;
        self.last = id;
        self.pending = Some(id);
        Ok(plan)
    }

    /// Acknowledge a known outcome only after execution or manual reconciliation.
    pub fn confirm(&mut self, id: u64) -> Result<(), Blocked> {
        match self.pending {
            Some(previous) if previous == id => {
                self.pending = None;
                Ok(())
            }
            Some(previous) => Err(Blocked::Reconcile(previous)),
            None => Err(Blocked::Replay),
        }
    }
}

impl Record {
    fn key(&self) -> (&str, ReferenceId) {
        (&self.library_id, self.reference_id)
    }

    fn validate(&self) -> Result<(), Blocked> {
        if self.library_id.trim().is_empty()
            || self.reference_id.0 <= 0
            || self.fingerprint.trim().is_empty()
        {
            return Err(Blocked::AmbiguousSource);
        }
        Ok(())
    }
}

struct Sources<'a> {
    tags: HashSet<String>,
    cited: Vec<&'a str>,
    bindings: HashMap<(&'a str, ReferenceId), &'a Source>,
}

impl<'a> Sources<'a> {
    fn inspect(snapshot: &'a Snapshot) -> Result<Self, Blocked> {
        let mut tags = HashSet::new();
        let mut bindings = HashMap::new();
        for source in &snapshot.sources {
            if source.tag.is_empty()
                || source.tag.trim() != source.tag
                || source.tag.chars().any(char::is_control)
                || !tags.insert(source.tag.to_lowercase())
            {
                return Err(Blocked::AmbiguousSource);
            }
            if let Some(record) = &source.managed {
                record.validate()?;
                if bindings.insert(record.key(), source).is_some()
                    || !source
                        .tag
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'_')
                {
                    return Err(Blocked::AmbiguousSource);
                }
                if source.fingerprint != record.fingerprint {
                    return Err(Blocked::SourceChanged);
                }
            }
        }
        let cited = snapshot.citation_sites()?.first_use;
        if cited.iter().any(|tag| !tags.contains(&tag.to_lowercase())) {
            return Err(Blocked::MissingSource);
        }

        Ok(Self {
            tags,
            cited,
            bindings,
        })
    }

    fn resolve(&self, record: Record, steps: &mut Vec<Step>) -> Result<String, Blocked> {
        record.validate()?;
        let tag = if let Some(source) = self.bindings.get(&record.key()) {
            if source.fingerprint != record.fingerprint {
                return Err(Blocked::ApprovalRequired);
            }
            source.tag.clone()
        } else {
            let tag = self.free_tag(record.reference_id);
            steps.push(Step::AddSource {
                tag: tag.clone(),
                record,
            });
            tag
        };
        Ok(tag)
    }

    fn free_tag(&self, id: ReferenceId) -> String {
        let base = format!("SCR{}", id.0);
        let mut tag = base.clone();
        let mut suffix = 2u64;
        while self.tags.contains(&tag.to_lowercase()) {
            tag = format!("{base}_{suffix}");
            suffix += 1;
        }
        tag
    }
}

impl Snapshot {
    /// Group tags sharing one native CITATION field. Word uses zero-based
    /// offsets and case-insensitive tags. Preserve each occurrence verbatim.
    pub fn citation_sites(&self) -> Result<citation_sites::Plan<&str>, Blocked> {
        self.sites_with(None)
    }

    fn sites_with<'a>(
        &'a self,
        insert: Option<&'a str>,
    ) -> Result<citation_sites::Plan<&'a str>, Blocked> {
        if self.citations.windows(2).any(|w| w[0].0 > w[1].0) {
            return Err(Blocked::UnsupportedFields);
        }
        let mut sites: Vec<_> = self
            .citations
            .chunk_by(|a, b| a.0 == b.0)
            .map(|group| {
                (
                    u64::from(group[0].0) + 1,
                    group
                        .iter()
                        .map(|(_, tag)| tag.as_str())
                        .collect::<Vec<_>>(),
                )
            })
            .collect();
        if let Some(tag) = insert {
            // Inserting at a field boundary creates a separate range. Its
            // final offset will only be known after Word has written it.
            let index = sites.partition_point(|(id, _)| *id <= u64::from(self.start));
            sites.insert(index, (u64::MAX, vec![tag]));
        }
        citation_sites::plan(sites, |tag| tag.to_lowercase()).ok_or(Blocked::UnsupportedFields)
    }

    /// Check the target story, selection, document permissions and citation mode.
    /// The same checks run again on the live read before every edit.
    pub fn check_access(&self) -> Result<(), Blocked> {
        self.check_readback()?;
        if self.start != self.end {
            return Err(Blocked::Selection);
        }
        Ok(())
    }

    /// Check document safety without requiring a new insertion point.
    /// Word may select the result of Fields.Add. This does not authorize
    /// an insertion, a new plan or the replacement of a selection.
    pub fn check_readback(&self) -> Result<(), Blocked> {
        for (condition, reason) in [
            (self.document_id.trim().is_empty(), Blocked::NoDocument),
            (self.read_only, Blocked::ReadOnly),
            (self.protected, Blocked::Protected),
            (!self.main_body, Blocked::OutsideBody),
            (self.tracked_changes, Blocked::TrackedChanges),
            (self.cwyw, Blocked::Cwyw),
            (self.other_bibliography, Blocked::OtherBibliography),
            (self.unsupported_fields, Blocked::UnsupportedFields),
            (self.bibliographies > 1, Blocked::MultipleBibliographies),
        ] {
            if condition {
                return Err(reason);
            }
        }
        Ok(())
    }

    fn plan(&self, operation: Operation) -> Result<Plan, Blocked> {
        let sources = Sources::inspect(self)?;
        let mut inserted = None;
        let mut steps = vec![];
        match operation {
            Operation::Insert(record) => {
                let tag = sources.resolve(record, &mut steps)?;
                inserted = Some(tag.clone());
                steps.push(Step::InsertCitation {
                    at: self.start,
                    tag,
                });
            }
            Operation::ApplyCorrection(record) => {
                record.validate()?;
                let source = sources
                    .bindings
                    .get(&record.key())
                    .ok_or(Blocked::MissingSource)?;
                if source.fingerprint != record.fingerprint {
                    let tag = source.tag.clone();
                    steps.push(Step::ReplaceSource {
                        tag: tag.clone(),
                        record,
                    });
                    steps.push(Step::UpdateCitations { tag });
                }
            }
            Operation::CreateBibliography if self.bibliographies == 0 => {
                steps.push(Step::AddBibliography { at: self.start });
            }
            Operation::Refresh if self.bibliographies == 0 => {
                return Err(Blocked::MissingBibliography);
            }
            Operation::CreateBibliography | Operation::Refresh => {}
        }
        if self.bibliographies == 1 {
            steps.push(Step::UpdateBibliography);
        }
        let cited = match inserted.as_deref() {
            Some(tag) => self.sites_with(Some(tag))?.first_use,
            None => sources.cited,
        };
        let cited_tags = cited.into_iter().map(str::to_owned).collect();
        Ok(Plan { steps, cited_tags })
    }
}
