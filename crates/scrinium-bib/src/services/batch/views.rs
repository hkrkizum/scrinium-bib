//! Bind and restore saved filters without relying on a window or a layout.
use crate::{
    contracts::{Query, Scope, SearchField},
    policy::{Area, Filters, SavedView},
};
use reference_domain::{Label, LabelId, LabelKind};
use reference_domain::DEFAULT_PAGE_SIZE as PAGE_SIZE;

impl Area {
    pub(crate) fn of(label: &Label) -> Self {
        match label.kind {
            LabelKind::Collection => Self::Collection(label.id.0),
            LabelKind::Tag => Self::Tag(label.id.0),
        }
    }

    fn scope(self) -> Scope {
        match self {
            Self::All => Scope::All,
            Self::Trash => Scope::Trash,
            Self::Collection(id) | Self::Tag(id) => Scope::Label(LabelId(id)),
        }
    }

    fn matches(self, labels: &[Label]) -> bool {
        matches!(self, Self::All | Self::Trash)
            || labels.iter().any(|label| Self::of(label) == self)
    }
}

impl Filters {
    /// Bind a tag or collection by ID. A missing binding must never mean All.
    pub(crate) fn capture(query: &Query, scope: Option<&Label>) -> Result<Self, &'static str> {
        let area = match query.scope {
            Scope::All => Area::All,
            Scope::Trash => Area::Trash,
            Scope::Label(id) => Area::of(scope.filter(|item| item.id == id).ok_or("view-missing")?),
        };
        let filters = Self {
            area,
            field: query.field,
            term: query.term.clone(),
            pdf: query.pdf,
            sort: query.sort,
        };
        if !filters.valid() || !filters.searchable() {
            return Err("view-invalid");
        }
        Ok(filters)
    }

    /// Parse advanced expressions only when saving or applying, never on every
    /// unrelated configuration read. Invalid expressions remain repairable.
    pub(crate) fn searchable(&self) -> bool {
        self.field != SearchField::Advanced
            || self.term.is_empty()
            || reference_storage::advanced::inspect(&self.term).is_ok()
    }

    /// Require the original ID and kind on the same snapshot as the results.
    pub(crate) fn matches_scope(&self, labels: &[Label]) -> bool {
        self.area.matches(labels)
    }

    /// Start a new search at page one. The caller supplies a fresh generation.
    pub(crate) fn query(&self) -> Query {
        Query {
            scope: self.area.scope(),
            field: self.field,
            term: self.term.clone(),
            pdf: self.pdf,
            sort: self.sort,
            offset: 0,
            limit: PAGE_SIZE,
            generation: 0,
        }
    }
}

impl SavedView {
    pub(crate) fn query(&self, labels: &[Label]) -> Result<Query, &'static str> {
        if !self.filters.matches_scope(labels) {
            return Err("view-missing");
        }
        if !self.filters.searchable() {
            return Err("view-invalid");
        }
        Ok(self.filters.query())
    }
}
