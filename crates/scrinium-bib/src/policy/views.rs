//! Serializable saved criteria and stable manuscript source identities.
use super::columns::{Column, SavedColumn};
use crate::contracts::SearchField;
use reference_application::{PdfFilter, SearchSort};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(remote = "PdfFilter", rename_all = "snake_case")]
enum Pdf {
    All,
    With,
    Without,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Area {
    All,
    Trash,
    Collection(i64),
    Tag(i64),
}

/// Criteria shared by named views and manuscript source comparisons.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Filters {
    pub(crate) area: Area,
    pub(crate) field: SearchField,
    pub(crate) term: String,
    #[serde(with = "Pdf")]
    pub(crate) pdf: PdfFilter,
    #[serde(with = "super::order")]
    pub(crate) sort: SearchSort,
}

impl Filters {
    pub(crate) fn valid(&self) -> bool {
        !matches!(self.area, Area::Tag(id) | Area::Collection(id) if id < 1)
            && self.term.len() <= 4096
            && !self.term.contains('\0')
            && (self.field == SearchField::Advanced || !self.term.contains(['\n', '\r', '\t']))
    }

    /// Bulk output excludes the trash even when saved as a regular view.
    pub(crate) fn active(&self) -> bool {
        self.area != Area::Trash
    }
}

pub(crate) fn valid_identity(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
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

    /// Reject invalid source metadata before committing or reading a manuscript.
    pub(crate) fn valid(&self) -> bool {
        let name = self.name();
        let valid_name =
            !name.is_empty() && name.trim() == name && !name.contains(char::is_control);
        let valid_id = match self {
            Self::NamedView { id, .. } | Self::NamedSearch { id, .. } => valid_identity(id),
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
    pub(crate) columns: Vec<SavedColumn>,
}

impl SavedView {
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
        self.columns.len() <= Column::defaults().len()
            && self.columns.iter().enumerate().all(|(index, col)| {
                (Column::MIN_WIDTH..=Column::MAX_WIDTH).contains(&col.width)
                    && Column::defaults().any(|known| known.name == col.name)
                    && !self.columns[..index]
                        .iter()
                        .any(|other| other.name == col.name)
            })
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
        columns: super::columns::SavedList::default().columns,
    }
}
