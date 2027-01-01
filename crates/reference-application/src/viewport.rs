//! Lightweight ordered identifiers and bounded table projections.
use crate::library::Library;
use crate::search::SearchRequest;
use reference_domain::TrashEntry;
use reference_domain::{Label, LabelId, Reference, ReferenceId, ReferenceKind};

/// Library scope before text filtering.
#[derive(Clone, Copy)]
pub enum ListScope {
    /// Active references, optionally restricted to a tag or collection.
    Active(Option<LabelId>),
    /// Trashed references.
    Trash,
}

/// Filter on registered PDF paths without accessing the file system.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PdfFilter {
    /// Ignore PDF associations.
    #[default]
    All,
    /// At least one managed copy or external link.
    With,
    /// No PDF path, including unresolved import references only.
    Without,
}

/// Sorted identities without bibliographic text.
pub struct ListIndex {
    /// Matching IDs in display order.
    pub ids: Vec<ReferenceId>,
    /// Shared definitions for the sidebar and row labels.
    pub labels: Vec<Label>,
}

/// Highest-priority stored PDF association, without file system access.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ListPdf {
    /// No association.
    None,
    /// Only unresolved import references.
    Unresolved,
    /// An associated PDF without a specific role.
    Other,
    /// A supplemental PDF.
    Supplement,
    /// The main paper.
    Main,
}

/// Compact row. Details and additional authors are fetched only on demand.
pub struct ListRow {
    /// Stable identity.
    pub id: ReferenceId,
    /// Citation key in its original spelling.
    pub key: String,
    /// Bibliographic record type.
    pub kind: ReferenceKind,
    /// PDF association, with the main paper taking precedence.
    pub pdf: ListPdf,
    /// Original title.
    pub title: String,
    /// Year, empty when unspecified.
    pub year: String,
    /// First author or organization.
    pub author: String,
    /// Journal or container.
    pub container: String,
    /// First work-level volume.
    pub volume: String,
    /// First work-level issue.
    pub issue: String,
    /// First work-level page range.
    pub pages: String,
    /// DOI as entered.
    pub doi: String,
    /// PMID including leading zeros.
    pub pmid: String,
    /// Tag and collection identifiers.
    pub labels: Vec<LabelId>,
    /// The exact trash entry shown when the row was fetched.
    pub trash: Option<TrashEntry>,
}

/// Storage operations for the virtual list.
pub trait ListStore {
    /// Failure reported by the read adapter.
    type Error: std::error::Error + 'static;

    /// Compute ordering and scope without loading full references.
    fn list_index(
        &mut self,
        request: SearchRequest<'_>,
        scope: ListScope,
    ) -> Result<ListIndex, Self::Error> {
        self.filtered_list_index(request, scope, PdfFilter::All)
    }
    /// Intersect the search and scope with the selected PDF association state.
    fn filtered_list_index(
        &mut self,
        request: SearchRequest<'_>,
        scope: ListScope,
        pdf: PdfFilter,
    ) -> Result<ListIndex, Self::Error>;
    /// Fetch one viewport in requested order.
    fn list_rows(&mut self, ids: &[ReferenceId], trash: bool) -> Result<Vec<ListRow>, Self::Error> {
        self.versioned_rows(ids, trash).map(|chunk| chunk.rows)
    }
    /// Fetch compact rows and their revision from one snapshot.
    fn versioned_rows(
        &mut self,
        ids: &[ReferenceId],
        trash: bool,
    ) -> Result<ListChunk, Self::Error>;
    /// Resolve active citation keys in selection order.
    fn list_keys(&mut self, ids: &[ReferenceId]) -> Result<Vec<String>, Self::Error>;
    /// Read an active record for editing.
    fn detail(&mut self, id: ReferenceId) -> Result<Option<Reference>, Self::Error>;
}

impl<S: ListStore> Library<S> {
    /// Return only the sorted identities and label catalog. Page bounds are ignored.
    pub fn list_index(
        &mut self,
        request: SearchRequest<'_>,
        scope: ListScope,
    ) -> Result<ListIndex, S::Error> {
        self.0.list_index(request, scope)
    }
    /// Filter by PDF association before computing the virtual list and page bounds.
    pub fn filtered_list_index(
        &mut self,
        request: SearchRequest<'_>,
        scope: ListScope,
        pdf: PdfFilter,
    ) -> Result<ListIndex, S::Error> {
        self.0.filtered_list_index(request, scope, pdf)
    }
    /// Read compact fields for the visible range and its neighbors.
    pub fn list_rows(
        &mut self,
        ids: &[ReferenceId],
        trash: bool,
    ) -> Result<Vec<ListRow>, S::Error> {
        self.0.list_rows(ids, trash)
    }
    /// Read a single versioned page for use with ListWindow.
    pub fn versioned_rows(
        &mut self,
        ids: &[ReferenceId],
        trash: bool,
    ) -> Result<ListChunk, S::Error> {
        self.0.versioned_rows(ids, trash)
    }
    /// Resolve the entire selection in order or fail if it is stale.
    pub fn list_keys(&mut self, ids: &[ReferenceId]) -> Result<Vec<String>, S::Error> {
        self.0.list_keys(ids)
    }
    /// Read all fields on demand by stable identity.
    pub fn detail(&mut self, id: ReferenceId) -> Result<Option<Reference>, S::Error> {
        self.0.detail(id)
    }
}

/// A compact projection read at one connection's external and local data revision.
pub struct ListChunk {
    /// Full display values in exactly the requested order.
    pub rows: Vec<ListRow>,
    /// Reuse requires the same connection and an exact match on both counters.
    pub revision: (i64, u64),
}

/// One bounded window per ordered search result. Clear on filter, generation or store change.
#[derive(Default)]
pub struct ListWindow {
    start: usize,
    rows: Vec<ListRow>,
    revision: Option<(i64, u64)>,
}

impl ListWindow {
    /// The currently materialized display values.
    pub fn rows(&self) -> &[ListRow] {
        &self.rows
    }

    /// Positions in the ordered search result currently held in memory.
    pub fn range(&self) -> std::ops::Range<usize> {
        self.start..self.start + self.rows.len()
    }

    /// Return the uncached leading or trailing slice. A jump, a change in order,
    /// or a window growing in both directions requires the full projection.
    pub fn missing(
        &self,
        ids: &[ReferenceId],
        target: std::ops::Range<usize>,
    ) -> std::ops::Range<usize> {
        let cached = self.range();
        let overlap = cached.start.max(target.start)..cached.end.min(target.end);
        if overlap.is_empty()
            || self.revision.is_none()
            || !ids.get(overlap.clone()).is_some_and(|expected| {
                self.rows[overlap.start - cached.start..overlap.end - cached.start]
                    .iter()
                    .map(|row| row.id)
                    .eq(expected.iter().copied())
            })
        {
            return target;
        }
        if target.start == overlap.start {
            overlap.end..target.end
        } else if target.end == overlap.end {
            target.start..overlap.start
        } else {
            target
        }
    }

    /// Accept one page, never mixing data revisions. On conflict the caller
    /// must refresh the ordered search result before asking for another page.
    pub fn merge(
        &mut self,
        ids: &[ReferenceId],
        target: std::ops::Range<usize>,
        mut chunk: ListChunk,
    ) -> bool {
        let missing = self.missing(ids, target.clone());
        if !ids.get(missing.clone()).is_some_and(|expected| {
            chunk
                .rows
                .iter()
                .map(|row| row.id)
                .eq(expected.iter().copied())
        }) || (missing != target && self.revision != Some(chunk.revision))
        {
            *self = Self::default();
            return false;
        }
        if missing == target {
            self.rows = chunk.rows;
        } else {
            let keep = target.start.max(self.start)..target.end.min(self.range().end);
            self.rows.truncate(keep.end - self.start);
            self.rows.drain(..keep.start - self.start);
            if missing.start == target.start {
                chunk.rows.append(&mut self.rows);
                self.rows = chunk.rows;
            } else {
                self.rows.append(&mut chunk.rows);
            }
        }
        self.start = target.start;
        self.revision = Some(chunk.revision);
        true
    }
}
