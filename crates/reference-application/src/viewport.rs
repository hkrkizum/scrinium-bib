//! Lightweight ordered identifiers and bounded table projections.
use crate::{Library, ReferenceStore, SearchRequest, TrashEntry};
use reference_domain::{Label, LabelId, Reference, ReferenceId};

/// Library scope before text filtering.
#[derive(Clone, Copy)]
pub enum ListScope {
    /// Active references, optionally restricted to a tag or collection.
    Active(Option<LabelId>),
    /// Trashed references.
    Trash,
}

/// Sorted identities without bibliographic text.
pub struct ListIndex {
    /// Matching IDs in display order.
    pub ids: Vec<ReferenceId>,
    /// Shared definitions for the sidebar and row labels.
    pub labels: Vec<Label>,
}

/// Compact row. Details and additional authors are fetched only on demand.
pub struct ListRow {
    /// Stable identity.
    pub id: ReferenceId,
    /// Citation key in its original spelling.
    pub key: String,
    /// Stored type code.
    pub kind: String,
    /// Original title.
    pub title: String,
    /// Year, empty when unspecified.
    pub year: String,
    /// First author or organization.
    pub author: String,
    /// Journal or container.
    pub container: String,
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
pub trait ListStore: ReferenceStore {
    /// Compute ordering and scope without loading full references.
    fn list_index(
        &mut self,
        request: SearchRequest<'_>,
        scope: ListScope,
    ) -> Result<ListIndex, Self::Error>;
    /// Fetch one viewport in requested order.
    fn list_rows(&mut self, ids: &[ReferenceId], trash: bool) -> Result<Vec<ListRow>, Self::Error>;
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
    /// Read compact fields for the visible range and its neighbors.
    pub fn list_rows(
        &mut self,
        ids: &[ReferenceId],
        trash: bool,
    ) -> Result<Vec<ListRow>, S::Error> {
        self.0.list_rows(ids, trash)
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
