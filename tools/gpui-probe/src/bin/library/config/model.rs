//! The app file stores device preferences. The portable file stores only
//! library policy, saved queries, import presets and presentation data.
use super::{default_root, invalid};
use reference_citation::{
    catalog::valid_revision,
    validation::{valid_id, valid_locale},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    io,
    path::{Path, PathBuf},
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
    #[serde(skip_serializing_if = "crate::theme::Mode::is_light")]
    pub(crate) theme: crate::theme::Mode,
    #[serde(skip_serializing_if = "crate::i18n::Language::is_japanese")]
    pub(crate) language: crate::i18n::Language,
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

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            config_version: 1,
            default_directory: default_root(),
            open_last_library: true,
            recent_limit: 10,
            font_family: String::new(),
            theme: crate::theme::Mode::default(),
            language: crate::i18n::Language::default(),
            font_size: 14,
            row_height: 32,
            paged: false,
            default_sort: "registration".into(),
            search_field: "title".into(),
            notifications: true,
            import_threshold_seconds: 2,
            external_viewer: false,
            style_favorites: Vec::new(),
            backup: BackupConfig::default(),
        }
    }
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
    pub(super) fn custom_sidebar(&self) -> bool {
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SavedEditor {
    pub(crate) collapsed: bool,
    pub(crate) show_empty: bool,
    pub(crate) fields: Vec<String>,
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
    pub(crate) views: BTreeMap<String, crate::saved_views::SavedView>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub(crate) papers: BTreeMap<String, crate::papers::Paper>,
    pub(crate) profiles: BTreeMap<String, ImportProfile>,
    pub(crate) list: Option<SavedList>,
    pub(crate) editor: BTreeMap<String, SavedEditor>,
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

pub(crate) fn absolute(path: &Path) -> bool {
    path.is_absolute()
        && path.to_str().is_some_and(|s| {
            !s.contains(char::is_control) && !s.starts_with(r"\\") && !s.starts_with("//")
        })
}

fn valid_name(name: &str, max: usize) -> bool {
    !name.is_empty()
        && name.trim() == name
        && !name.contains(char::is_control)
        && name.chars().count() <= max
}

// A profile can have been saved on another OS. Loading its text never grants
// access to that directory. The import dialog requires a local path and review.
fn portable_root(path: &Path) -> bool {
    let Some(value) = path.to_str() else {
        return false;
    };
    if value.is_empty() || absolute(path) {
        return true;
    }
    let bytes = value.as_bytes();
    !value.contains(char::is_control)
        && ((value.starts_with('/') && !value.starts_with("//"))
            || (bytes.len() >= 3
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && matches!(bytes[2], b'/' | b'\\')))
}

impl AppConfig {
    pub(crate) fn validate(&self) -> io::Result<()> {
        let b = &self.backup;
        let mut favorites = HashSet::new();
        let valid = self.config_version == 1
            && absolute(&self.default_directory)
            && self
                .style_favorites
                .iter()
                .all(|id| valid_id(id) && favorites.insert(id))
            && (1..=50).contains(&self.recent_limit)
            && crate::fonts::valid_family(&self.font_family)
            && (12..=20).contains(&self.font_size)
            && (24..=56).contains(&self.row_height)
            && self.import_threshold_seconds <= 3600
            && super::order::startup(&self.default_sort).is_some()
            && matches!(
                self.search_field.as_str(),
                "title"
                    | "author"
                    | "journal"
                    | "year"
                    | "doi"
                    | "pmid"
                    | "abstract"
                    | "tag"
                    | "key"
                    | "advanced"
            )
            && (b.directory.as_os_str().is_empty() || absolute(&b.directory))
            && (1..=1440).contains(&b.idle_minutes)
            && (1..=90).contains(&b.daily)
            && b.weekly <= 52
            && b.monthly <= 120
            && (1..=3650).contains(&b.days_since_full_backup)
            && (1..=1_000_000).contains(&b.unprotected_size_mb)
            && (1..=1_000_000).contains(&b.unprotected_pdf_count)
            && (1..=1_000_000).contains(&b.bulk_import_threshold);
        valid.then_some(()).ok_or_else(invalid)
    }
}

pub(crate) fn valid_identity(id: &str) -> bool {
    id.len() == 32
        && id
            .bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

impl LibraryConfig {
    pub(crate) fn has_source_ids(&self) -> bool {
        !self.view_ids.is_empty()
            || !self.search_ids.is_empty()
            || self.papers.values().any(|paper| paper.identity.is_some())
    }

    fn identities_valid(&self) -> bool {
        let mut seen = HashSet::new();
        self.search_ids
            .keys()
            .all(|k| self.searches.contains_key(k))
            && self.view_ids.keys().all(|k| self.views.contains_key(k))
            && self
                .view_ids
                .values()
                .chain(self.search_ids.values())
                .map(String::as_str)
                .chain(self.papers.values().filter_map(|p| p.identity.as_deref()))
                .all(|id| valid_identity(id) && seen.insert(id))
    }

    pub(crate) fn validate(&self) -> io::Result<()> {
        let valid = self.config_version == 1
            && self
                .list
                .as_ref()
                .is_none_or(|list| crate::layout::Layout::restore(Path::new(""), list).is_some())
            && self.editor.iter().all(|(code, layout)| {
                reference_domain::ReferenceKind::from_code(code)
                    .and_then(|kind| crate::editor_settings::Layout::restore(kind, layout))
                    .is_some()
            })
            && matches!(self.copy_format.as_str(), "key" | "at" | "quarto")
            && valid_id(&self.style_id)
            && (self.style_title.is_empty() || valid_name(&self.style_title, 2048))
            && (self.style_revision.is_empty() || valid_revision(&self.style_revision))
            && (self.style_locale.is_empty() || valid_locale(&self.style_locale))
            && reference_domain::ReferenceKind::from_code(&self.default_kind).is_some()
            && reference_storage::naming::valid_key_template(&self.key_template)
            && reference_storage::naming::valid_pdf_template(&self.pdf_template)
            && self
                .duplicate_exclusions
                .iter()
                .all(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            && self.identities_valid()
            && self
                .views
                .iter()
                .all(|(name, view)| valid_name(name, 120) && view.valid())
            && self
                .papers
                .iter()
                .all(|(name, paper)| valid_name(name, 120) && paper.valid())
            && self.searches.iter().all(|(name, query)| {
                valid_name(name, 120)
                    && !query.is_empty()
                    && query.len() <= 4096
                    && !query.contains('\0')
            })
            && self.profiles.iter().all(|(name, p)| {
                valid_name(name, 120)
                    && matches!(p.format.as_str(), "endnote" | "ris" | "nbib" | "bibtex")
                    && valid_name(&p.source, 512)
                    && portable_root(&p.root)
            });
        valid.then_some(()).ok_or_else(invalid)
    }

    // Compare only fields that inherit_data does not refresh from disk.
    pub(super) fn same_policy(&self, other: &Self) -> bool {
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

impl Preferences {
    pub(crate) fn validate(&self) -> io::Result<()> {
        self.app.validate()?;
        self.library.validate()
    }
}

#[cfg(test)]
mod duplicate_tests {
    use super::LibraryConfig;
    #[test]
    fn duplicate_dismissals_are_preserved_and_old_toml_loads()
    -> Result<(), Box<dyn std::error::Error>> {
        let mut current: LibraryConfig = toml::from_str("config_version = 1")?;
        assert!(current.duplicate_exclusions.is_empty());
        let signature = "a".repeat(64);
        current.duplicate_exclusions.insert(signature.clone());
        current.validate()?;
        let mut from_settings = LibraryConfig::default();
        from_settings.inherit_data(toml::from_str(&toml::to_string(&current)?)?);
        assert!(from_settings.duplicate_exclusions.contains(&signature));
        from_settings.duplicate_exclusions.insert("bad".into());
        assert!(from_settings.validate().is_err());
        Ok(())
    }
}
