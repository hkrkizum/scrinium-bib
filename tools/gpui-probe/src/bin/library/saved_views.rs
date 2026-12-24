//! Named, dynamic library views. Never persist matched IDs or display generations.

mod dialog;
#[cfg(test)]
mod tests;

use std::{io, path::Path};

use reference_application::{PdfFilter, SearchSort};
use reference_domain::{Label, LabelId, LabelKind};
use serde::{Deserialize, Serialize};

use crate::{
    config::{self, SavedColumn},
    layout::{Column, Layout},
    pagination::PAGE_SIZE,
    worker::{Query, Scope, SearchField},
};

#[derive(Serialize, Deserialize)]
#[serde(remote = "PdfFilter", rename_all = "snake_case")]
enum Pdf {
    All,
    With,
    Without,
}

impl config::LibraryConfig {
    pub(crate) fn uses_order(&self, matches: fn(SearchSort) -> bool) -> bool {
        let sorted = |filters: &Filters| matches(filters.sort);
        self.views.values().any(|v| sorted(&v.filters))
            || self.papers.values().any(|p| match &p.origin {
                Some(
                    Origin::Search { filters, .. }
                    | Origin::NamedSearch { filters, .. }
                    | Origin::Collection { filters, .. },
                ) => sorted(filters),
                _ => false,
            })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Area {
    All,
    Trash,
    Collection(i64),
    Tag(i64),
}

impl Area {
    fn of(label: &Label) -> Self {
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

/// Criteria shared by named views and manuscript source comparisons.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Filters {
    area: Area,
    field: SearchField,
    term: String,
    #[serde(with = "Pdf")]
    pdf: PdfFilter,
    #[serde(with = "config::order")]
    sort: SearchSort,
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

    fn valid(&self) -> bool {
        !matches!(self.area, Area::Tag(id) | Area::Collection(id) if id < 1)
            && self.term.len() <= 4096
            && !self.term.contains('\0')
            && (self.field == SearchField::Advanced || !self.term.contains(['\n', '\r', '\t']))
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

    /// Bulk output excludes the trash even when saved as a regular view.
    pub(crate) fn active(&self) -> bool {
        self.area != Area::Trash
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

/// A manuscript's original source for detecting additions after a restart.
/// This never replaces the manuscript's frozen selection or citation order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Origin {
    Collection {
        name: String,
        filters: Filters,
    },
    Search {
        name: String,
        filters: Filters,
    },
    View(String),
    NamedView {
        name: String,
        id: String,
    },
    NamedSearch {
        name: String,
        id: String,
        filters: Filters,
    },
}

impl Origin {
    /// The name at selection time. Collections are tracked by ID after renames.
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::Collection { name, .. }
            | Self::Search { name, .. }
            | Self::View(name)
            | Self::NamedView { name, .. }
            | Self::NamedSearch { name, .. } => name,
        }
    }

    /// The current definition is resolved only by stable identity.
    pub(crate) fn current_name<'a>(&self, cfg: &'a config::LibraryConfig) -> Option<&'a str> {
        let (ids, id) = match self {
            Self::NamedView { id, .. } => (&cfg.view_ids, id),
            Self::NamedSearch { id, .. } => (&cfg.search_ids, id),
            _ => return None,
        };
        ids.iter()
            .find(|(_, value)| *value == id)
            .map(|(name, _)| name.as_str())
    }

    /// Reject invalid source metadata before committing or reading a manuscript.
    pub(crate) fn valid(&self) -> bool {
        let name = self.name();
        let valid_name =
            !name.is_empty() && name.trim() == name && !name.contains(char::is_control);
        let valid_id = match self {
            Self::NamedView { id, .. } | Self::NamedSearch { id, .. } => config::valid_identity(id),
            _ => true,
        };
        valid_name
            && valid_id
            && match self {
                Self::Collection { filters, .. } => {
                    matches!(filters.area, Area::Collection(_)) && filters.valid()
                }
                Self::Search { filters, .. } | Self::NamedSearch { filters, .. } => {
                    name.chars().count() <= 120
                        && filters.valid()
                        && filters.active()
                        && filters.field == SearchField::Advanced
                        && filters.term.is_empty()
                }
                Self::View(_) | Self::NamedView { .. } => name.chars().count() <= 120,
            }
    }
}

/// A saved view changes table columns without changing pane widths or visibility.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedView {
    pub(crate) filters: Filters,
    columns: Vec<SavedColumn>,
}

impl SavedView {
    /// Save the last submitted query, not an unsubmitted draft in the search box.
    pub(crate) fn capture(
        query: &Query,
        labels: &[Label],
        layout: &Layout,
    ) -> Result<Self, &'static str> {
        let scope = labels
            .iter()
            .find(|label| query.scope == Scope::Label(label.id));
        Ok(Self {
            filters: Filters::capture(query, scope)?,
            columns: layout.saved().columns,
        })
    }

    /// Validate column identities, widths and the mandatory title column.
    pub(crate) fn valid(&self) -> bool {
        if !self.filters.valid()
            || !self
                .columns
                .iter()
                .any(|col| col.name == "title" && col.visible)
        {
            return false;
        }
        self.columns.len() <= Layout::default_columns().len()
            && self.columns.iter().enumerate().all(|(index, col)| {
                (Column::MIN_WIDTH..=Column::MAX_WIDTH).contains(&col.width)
                    && Layout::default_columns().any(|known| known.name == col.name)
                    && !self.columns[..index]
                        .iter()
                        .any(|other| other.name == col.name)
            })
    }

    fn query(&self, labels: &[Label]) -> Result<Query, &'static str> {
        if !self.filters.matches_scope(labels) {
            return Err("view-missing");
        }
        if !self.filters.searchable() {
            return Err("view-invalid");
        }
        Ok(self.filters.query())
    }

    fn restore_layout(
        &self,
        db: &Path,
        current: &Layout,
        name: &str,
    ) -> Result<Layout, &'static str> {
        let mut layout = None;
        let mut error = "preset-write-error";
        config::update_library(db, |cfg| {
            if cfg.views.get(name) != Some(self) {
                error = "preset-stale";
                return Err(io::Error::other(error));
            }
            // Views own the table columns. Keep the latest pane widths and
            // sidebar ordering even if another window changed them.
            let list = cfg.list.get_or_insert_with(|| current.saved());
            list.columns.clone_from(&self.columns);
            layout = Layout::restore(db, list);
            if layout.is_none() {
                error = "view-invalid";
                return Err(io::Error::other(error));
            }
            Ok(())
        })
        .map_err(|_| error)?;
        layout.ok_or("view-invalid")
    }
}

#[cfg(test)]
/// Synthetic settings fixture for config migration and backup tests.
pub(crate) fn test_view() -> SavedView {
    SavedView {
        filters: Filters {
            area: Area::All,
            field: SearchField::Title,
            term: "Orbit".into(),
            pdf: PdfFilter::All,
            sort: SearchSort::Registration,
        },
        columns: Layout::defaults(Path::new("")).saved().columns,
    }
}
