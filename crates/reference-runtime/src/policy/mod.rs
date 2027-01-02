//! Saved library policy and device settings. No renderer, database or filesystem access.
mod columns;
mod device;
pub mod editor;
pub mod keymap;
pub mod order;
mod paper;
mod views;

pub use self::columns::{Column, MIN_LEFT, MIN_RIGHT, SavedColumn, SavedList};
pub use self::device::{Language, Mode, valid_family};
pub use self::editor::SavedEditor;
pub use self::paper::{Entry, MAX_WORKS, Paper};
pub use self::views::{Area, Filters, Origin, SavedView, valid_identity};
#[cfg(any(test, feature = "test-support"))]
pub use self::{paper::sample_paper, views::test_view};

use crate::contracts::SearchField;
use reference_application::SearchSort;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    pub app: AppConfig,
    pub library: LibraryConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AppConfig {
    pub config_version: u32,
    pub default_directory: PathBuf,
    pub open_last_library: bool,
    pub recent_limit: usize,
    /// Empty keeps the platform default and the previous configuration format.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub font_family: String,
    /// Omit the original light theme to keep older settings readable.
    #[serde(skip_serializing_if = "Mode::is_light")]
    pub theme: Mode,
    #[serde(skip_serializing_if = "Language::is_japanese")]
    pub language: Language,
    pub font_size: u16,
    pub row_height: u16,
    pub paged: bool,
    pub default_sort: String,
    pub search_field: String,
    pub notifications: bool,
    pub import_threshold_seconds: u64,
    pub external_viewer: bool,
    /// Style IDs marked on this device, independent of any library.
    pub style_favorites: Vec<String>,
    pub backup: BackupConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BackupConfig {
    pub directory: PathBuf,
    pub enabled: bool,
    pub idle_minutes: u64,
    pub daily: usize,
    pub weekly: usize,
    pub monthly: usize,
    pub before_bulk_import: bool,
    pub bulk_import_threshold: usize,
    pub before_bulk_delete: bool,
    pub reminder: bool,
    pub days_since_full_backup: u64,
    pub unprotected_pdf_count: u64,
    pub unprotected_size_mb: u64,
    pub zip: bool,
}

impl AppConfig {
    pub fn search(&self) -> SearchField {
        match self.search_field.as_str() {
            "author" => SearchField::Author,
            "journal" => SearchField::Container,
            "year" => SearchField::Year,
            "doi" => SearchField::Doi,
            "pmid" => SearchField::Pmid,
            "abstract" => SearchField::Abstract,
            "tag" => SearchField::Tag,
            "key" => SearchField::CitationKey,
            "advanced" => SearchField::Advanced,
            _ => SearchField::Title,
        }
    }
    pub fn sort(&self) -> SearchSort {
        order::startup(&self.default_sort).unwrap_or(SearchSort::Registration)
    }
}

impl Default for BackupConfig {
    fn default() -> Self {
        Self {
            directory: PathBuf::new(),
            enabled: true,
            idle_minutes: 10,
            daily: 7,
            weekly: 4,
            monthly: 12,
            before_bulk_import: true,
            bulk_import_threshold: 100,
            before_bulk_delete: true,
            reminder: true,
            days_since_full_backup: 30,
            unprotected_pdf_count: 100,
            unprotected_size_mb: 1024,
            zip: false,
        }
    }
}

#[derive(Default, Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ImportProfile {
    pub source: String,
    pub format: String,
    pub root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LibraryConfig {
    pub config_version: u32,
    pub key_template: String,
    pub pdf_template: String,
    pub copy_format: String,
    /// Citation style chosen for this library, independent of key copying.
    pub style_id: String,
    /// A label for the quick menu. Resolution always checks the ID and revision.
    pub style_title: String,
    /// Empty follows the bundled style. Otherwise pin the resolved revision.
    pub style_revision: String,
    /// Empty selects the locale automatically.
    pub style_locale: String,
    pub external_pdf: bool,
    pub default_kind: String,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub duplicate_exclusions: BTreeSet<String>,
    pub searches: BTreeMap<String, String>,
    // Keep the original definition tables readable. Absent IDs denote
    // pre-identity definitions until the user explicitly selects or edits one.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub search_ids: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub view_ids: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub views: BTreeMap<String, SavedView>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub papers: BTreeMap<String, Paper>,
    pub profiles: BTreeMap<String, ImportProfile>,
    pub list: Option<SavedList>,
    pub editor: BTreeMap<String, SavedEditor>,
}

impl LibraryConfig {
    /// Tracked outputs resolve papers, named filters and their stable bindings.
    /// Column order, pane geometry and editor preferences never select a work.
    pub(crate) fn same_sources(&self, other: &Self) -> bool {
        self.search_ids == other.search_ids
            && self.view_ids == other.view_ids
            && self.searches == other.searches
            && self.papers == other.papers
            && self.views.len() == other.views.len()
            && self.views.iter().all(|(name, view)| {
                other
                    .views
                    .get(name)
                    .is_some_and(|next| next.filters == view.filters)
            })
    }

    /// Keep only the policy used by the library and preferences windows.
    /// Dialogs read named data on demand. Saving preferences inherits the
    /// latest on-disk tables under the settings lock.
    pub fn for_window(self) -> Self {
        Self {
            config_version: self.config_version,
            key_template: self.key_template,
            pdf_template: self.pdf_template,
            copy_format: self.copy_format,
            style_id: self.style_id,
            style_title: self.style_title,
            style_revision: self.style_revision,
            style_locale: self.style_locale,
            external_pdf: self.external_pdf,
            default_kind: self.default_kind,
            ..Self::default()
        }
    }

    pub fn uses_order(&self, matches: fn(SearchSort) -> bool) -> bool {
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

impl Origin {
    /// The current definition is resolved only by stable identity.
    pub fn current_name<'a>(&self, cfg: &'a LibraryConfig) -> Option<&'a str> {
        let (ids, id) = match self {
            Self::NamedView { id, .. } => (&cfg.view_ids, id),
            Self::NamedSearch { id, .. } => (&cfg.search_ids, id),
            _ => return None,
        };
        ids.iter()
            .find(|(_, value)| *value == id)
            .map(|(name, _)| name.as_str())
    }
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            config_version: 1,
            key_template: "{author}{year}".into(),
            pdf_template: "{original}".into(),
            copy_format: "key".into(),
            style_id: "http://www.zotero.org/styles/nlm-citation-sequence".into(),
            style_title: String::new(),
            style_revision: String::new(),
            style_locale: String::new(),
            external_pdf: false,
            default_kind: "article-journal".into(),
            duplicate_exclusions: BTreeSet::new(),
            searches: BTreeMap::new(),
            search_ids: BTreeMap::new(),
            view_ids: BTreeMap::new(),
            views: BTreeMap::new(),
            papers: BTreeMap::new(),
            profiles: BTreeMap::new(),
            list: None,
            editor: BTreeMap::new(),
        }
    }
}

impl LibraryConfig {
    // Compare only fields that inherit_data does not refresh from disk.
    pub fn same_policy(&self, other: &Self) -> bool {
        self.config_version == other.config_version
            && self.key_template == other.key_template
            && self.pdf_template == other.pdf_template
            && self.copy_format == other.copy_format
            && self.external_pdf == other.external_pdf
            && self.default_kind == other.default_kind
    }

    pub fn inherit_data(&mut self, current: Self) {
        self.style_id = current.style_id;
        self.style_title = current.style_title;
        self.style_revision = current.style_revision;
        self.style_locale = current.style_locale;
        self.profiles = current.profiles;
        self.duplicate_exclusions = current.duplicate_exclusions;
        self.searches = current.searches;
        self.search_ids = current.search_ids;
        self.view_ids = current.view_ids;
        self.views = current.views;
        self.papers = current.papers;
        self.list = current.list;
        self.editor = current.editor;
    }
}
