//! Validate external style identifiers and saved library data before publication.
use crate::policy::{
    AppConfig, LibraryConfig, MAX_WORKS, Origin, Paper, Preferences, editor, order, valid_family,
    valid_identity,
};
use reference_citation::{
    catalog::valid_revision,
    validation::{valid_id, valid_locale},
};
use reference_domain::CitationKey;
use std::collections::{HashMap, HashSet};
use std::{io, path::Path};

impl Paper {
    /// Validate the entire selection before reading or replacing a manuscript.
    pub(crate) fn valid(&self) -> bool {
        let mut ids = HashMap::new();
        let mut group = HashSet::new();
        let mut keys = HashSet::new();
        (1..=MAX_WORKS).contains(&self.entries.len())
            && self.identity.as_deref().is_none_or(|id| {
                id.len() == 32
                    && id
                        .bytes()
                        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
            })
            && valid_id(&self.style)
            && valid_revision(&self.revision)
            && (self.locale.is_empty() || valid_locale(&self.locale))
            && self.origin.as_ref().is_none_or(Origin::valid)
            && self.entries.iter().enumerate().all(|(i, entry)| {
                if entry.new_site {
                    if i == 0 {
                        return false;
                    }
                    group.clear();
                }
                let identity = (&entry.key, &entry.fingerprint);
                let consistent = match ids.insert(entry.id, identity) {
                    Some(earlier) => earlier == identity,
                    None => keys.insert(&entry.key),
                };
                consistent
                    && entry.id > 0
                    && group.insert(entry.id)
                    && CitationKey::new(&entry.key).is_some()
                    && !entry.page.contains(char::is_control)
                    && valid_revision(&entry.fingerprint)
            })
    }
}

pub(super) fn invalid() -> io::Error {
    io::ErrorKind::InvalidData.into()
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
            && valid_family(&self.font_family)
            && (12..=20).contains(&self.font_size)
            && (24..=56).contains(&self.row_height)
            && self.import_threshold_seconds <= 3600
            && order::startup(&self.default_sort).is_some()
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

impl LibraryConfig {
    pub(super) fn has_source_ids(&self) -> bool {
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
                .is_none_or(|list| list.resolved_columns().is_some())
            && self.editor.iter().all(|(code, layout)| {
                reference_domain::ReferenceKind::from_code(code)
                    .and_then(|kind| editor::Layout::restore(kind, layout))
                    .is_some()
            })
            && matches!(self.copy_format.as_str(), "key" | "at" | "quarto")
            && valid_id(&self.style_id)
            && (self.style_title.is_empty() || valid_name(&self.style_title, 2048))
            && (self.style_revision.is_empty() || valid_revision(&self.style_revision))
            && (self.style_locale.is_empty() || valid_locale(&self.style_locale))
            && reference_domain::ReferenceKind::from_code(&self.default_kind).is_some()
            && reference_application::naming::valid_key_template(&self.key_template)
            && reference_application::naming::valid_pdf_template(&self.pdf_template)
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
