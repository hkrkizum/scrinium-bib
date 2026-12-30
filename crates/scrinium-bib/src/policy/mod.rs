//! Saved library policy and device settings. No renderer, database or filesystem access.
mod columns;
mod device;
pub(crate) mod editor;
pub(crate) mod keymap;
pub(crate) mod order;
mod paper;
mod views;

pub(crate) use self::columns::{Column, MIN_LEFT, MIN_RIGHT, SavedColumn, SavedList};
pub(crate) use self::device::{Language, Mode, valid_family};
pub(crate) use self::editor::SavedEditor;
pub(crate) use self::paper::{Entry, MAX_WORKS, Paper};
pub(crate) use self::views::{Area, Filters, Origin, SavedView, valid_identity};
#[cfg(test)]
pub(crate) use self::{paper::sample_paper, views::test_view};

use crate::contracts::SearchField;
use reference_application::SearchSort;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Preferences {
    pub(crate) app: AppConfig,
    pub(crate) library: LibraryConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct AppConfig {
    pub(crate) config_version: u32,
    pub(crate) default_directory: PathBuf,
    pub(crate) open_last_library: bool,
    pub(crate) recent_limit: usize,
    /// Empty keeps the platform default and the previous configuration format.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) font_family: String,
    /// Omit the original light theme to keep older settings readable.
    #[serde(skip_serializing_if = "Mode::is_light")]
    pub(crate) theme: Mode,
    #[serde(skip_serializing_if = "Language::is_japanese")]
    pub(crate) language: Language,
    pub(crate) font_size: u16,
    pub(crate) row_height: u16,
    pub(crate) paged: bool,
    pub(crate) default_sort: String,
    pub(crate) search_field: String,
    pub(crate) notifications: bool,
    pub(crate) import_threshold_seconds: u64,
    pub(crate) external_viewer: bool,
    /// Style IDs marked on this device, independent of any library.
    pub(crate) style_favorites: Vec<String>,
    pub(crate) backup: BackupConfig,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct BackupConfig {
    pub(crate) directory: PathBuf,
    pub(crate) enabled: bool,
    pub(crate) idle_minutes: u64,
    pub(crate) daily: usize,
    pub(crate) weekly: usize,
    pub(crate) monthly: usize,
    pub(crate) before_bulk_import: bool,
    pub(crate) bulk_import_threshold: usize,
    pub(crate) before_bulk_delete: bool,
    pub(crate) reminder: bool,
    pub(crate) days_since_full_backup: u64,
    pub(crate) unprotected_pdf_count: u64,
    pub(crate) unprotected_size_mb: u64,
    pub(crate) zip: bool,
}

impl AppConfig {
    pub(crate) fn search(&self) -> SearchField {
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
    pub(crate) fn sort(&self) -> SearchSort {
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
pub(crate) struct ImportProfile {
    pub(crate) source: String,
    pub(crate) format: String,
    pub(crate) root: PathBuf,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct LibraryConfig {
    pub(crate) config_version: u32,
    pub(crate) key_template: String,
    pub(crate) pdf_template: String,
    pub(crate) copy_format: String,
    /// Citation style chosen for this library, independent of key copying.
    pub(crate) style_id: String,
    /// A label for the quick menu. Resolution always checks the ID and revision.
    pub(crate) style_title: String,
    /// Empty follows the bundled style. Otherwise pin the resolved revision.
    pub(crate) style_revision: String,
    /// Empty selects the locale automatically.
    pub(crate) style_locale: String,
    pub(crate) external_pdf: bool,
    pub(crate) default_kind: String,
    #[serde(skip_serializing_if = "BTreeSet::is_empty")]
    pub(crate) duplicate_exclusions: BTreeSet<String>,
    pub(crate) searches: BTreeMap<String, String>,
    // Keep the original definition tables readable. Absent IDs denote
    // pre-identity definitions until the user explicitly selects or edits one.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) search_ids: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) view_ids: BTreeMap<String, String>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) views: BTreeMap<String, SavedView>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) papers: BTreeMap<String, Paper>,
    pub(crate) profiles: BTreeMap<String, ImportProfile>,
    pub(crate) list: Option<SavedList>,
    pub(crate) editor: BTreeMap<String, SavedEditor>,
}

impl LibraryConfig {
    /// Keep only the policy used by the library and preferences windows.
    /// Dialogs read named data on demand. Saving preferences inherits the
    /// latest on-disk tables under the settings lock.
    pub(crate) fn for_window(self) -> Self {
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

impl Origin {
    /// The current definition is resolved only by stable identity.
    pub(crate) fn current_name<'a>(&self, cfg: &'a LibraryConfig) -> Option<&'a str> {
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
    pub(crate) fn same_policy(&self, other: &Self) -> bool {
        self.config_version == other.config_version
            && self.key_template == other.key_template
            && self.pdf_template == other.pdf_template
            && self.copy_format == other.copy_format
            && self.external_pdf == other.external_pdf
            && self.default_kind == other.default_kind
    }

    pub(crate) fn inherit_data(&mut self, current: Self) {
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
