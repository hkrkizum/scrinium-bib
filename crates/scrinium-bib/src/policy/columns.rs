//! Shared schema for the live table, library settings and named views.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedList {
    pub(crate) left: u16,
    pub(crate) right: u16,
    pub(crate) left_collapsed: bool,
    pub(crate) right_collapsed: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) collection_order: Vec<i64>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) tag_order: Vec<i64>,
    pub(crate) columns: Vec<SavedColumn>,
}

impl SavedList {
    /// Earlier readers reject these optional order fields when present.
    pub(crate) fn custom_sidebar(&self) -> bool {
        !self.collection_order.is_empty() || !self.tag_order.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedColumn {
    pub(crate) name: String,
    pub(crate) width: u16,
    pub(crate) visible: bool,
}

// The saved width is a preference, independent of temporary window constraints.
pub(crate) const MIN_LEFT: u16 = 180;
pub(crate) const MIN_RIGHT: u16 = 360;
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Column {
    pub name: &'static str,
    pub width: u16,
    pub visible: bool,
}

impl Column {
    pub(crate) const MIN_WIDTH: u16 = 46;
    pub(crate) const MAX_WIDTH: u16 = 440;

    /// Canonical column names are also the keys for saved views and captions.
    pub(crate) fn defaults() -> impl ExactSizeIterator<Item = Column> {
        [
            ("pdf", 48, true),
            ("year", 54, true),
            ("lead", 90, true),
            ("title", 154, true),
            ("publication", 85, true),
            ("type", 94, true),
            ("volume", 46, true),
            ("issue", 46, true),
            ("pages", 78, true),
            ("tag", 84, true),
            ("key", 104, false),
            ("DOI", 148, false),
            ("PMID", 88, false),
        ]
        .into_iter()
        .map(|(name, width, visible)| Column {
            name,
            width,
            visible,
        })
    }
}

impl From<&Column> for SavedColumn {
    fn from(column: &Column) -> Self {
        Self {
            name: column.name.into(),
            width: column.width,
            visible: column.visible,
        }
    }
}

impl Default for SavedList {
    fn default() -> Self {
        Self {
            left: Self::DEFAULT_LEFT,
            right: Self::DEFAULT_RIGHT,
            left_collapsed: false,
            right_collapsed: false,
            collection_order: Vec::new(),
            tag_order: Vec::new(),
            columns: Column::defaults().map(|c| SavedColumn::from(&c)).collect(),
        }
    }
}

impl SavedList {
    pub(crate) const DEFAULT_LEFT: u16 = 228;
    pub(crate) const DEFAULT_RIGHT: u16 = 396;

    /// Missing columns are appended for compatibility. Unknown or duplicate
    /// names cannot be mapped back to the persisted layout.
    pub(crate) fn resolved_columns(&self) -> Option<Vec<Column>> {
        let mut remaining = Column::defaults().collect::<Vec<_>>();
        let mut columns = Vec::with_capacity(remaining.len());
        for saved in &self.columns {
            let mut column =
                remaining.remove(remaining.iter().position(|col| col.name == saved.name)?);
            column.width = saved.width.clamp(Column::MIN_WIDTH, Column::MAX_WIDTH);
            column.visible = saved.visible || column.name == "title";
            columns.push(column);
        }
        columns.extend(remaining);
        Some(columns)
    }
}
