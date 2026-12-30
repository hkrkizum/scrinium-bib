//! Per-library presentation settings. Field values never enter this file.

use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
};

use crate::config::{self, SavedEditor};
use reference_domain::ReferenceKind;

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Choice {
    pub(super) key: &'static str,
    pub(super) enabled: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Layout {
    pub(super) collapsed: bool,
    pub(super) show_empty: bool,
    pub(super) fields: Vec<Choice>,
}

impl Layout {
    pub(super) fn new(kind: ReferenceKind) -> Self {
        let mut keys = kind.recommended_fields().to_vec();
        for key in [
            "affiliation",
            "role",
            "orcid",
            "language",
            "translated-title",
            "short-title",
            "keyword",
            "url",
            "rights",
            "notes",
            "research-notes",
        ] {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        Self {
            collapsed: false,
            show_empty: true,
            fields: keys
                .into_iter()
                .map(|key| Choice { key, enabled: true })
                .collect(),
        }
    }

    pub(super) fn offered(&self) -> Vec<&'static str> {
        self.fields
            .iter()
            .filter(|field| field.enabled)
            .map(|field| field.key)
            .collect()
    }

    fn saved(&self) -> SavedEditor {
        SavedEditor {
            collapsed: self.collapsed,
            show_empty: self.show_empty,
            fields: self
                .fields
                .iter()
                .map(|f| format!("{}{}", if f.enabled { "" } else { "-" }, f.key))
                .collect(),
        }
    }

    pub(super) fn restore(kind: ReferenceKind, saved: &SavedEditor) -> Option<Self> {
        let mut layout = Layout::new(kind);
        layout.collapsed = saved.collapsed;
        layout.show_empty = saved.show_empty;
        let parts = &saved.fields;
        let mut remaining = std::mem::take(&mut layout.fields);
        for token in parts {
            let (key, enabled) = token
                .strip_prefix('-')
                .map_or((token.as_str(), true), |key| (key, false));
            let index = remaining.iter().position(|field| field.key == key)?;
            let mut field = remaining.remove(index);
            field.enabled = enabled;
            layout.fields.push(field);
        }
        // Keep new standard fields available after an application update.
        layout.fields.extend(remaining);
        Some(layout)
    }
}

#[derive(Default)]
pub(super) struct EditorSettings {
    path: Option<PathBuf>,
    layouts: HashMap<ReferenceKind, Layout>,
}

impl EditorSettings {
    #[cfg(test)]
    pub(super) fn load(db: &Path) -> Self {
        config::library(db)
            .and_then(|lib| Self::from_editor(db, lib.editor))
            .unwrap_or_default()
    }

    pub(super) fn from_editor(
        db: &Path,
        mut editor: BTreeMap<String, SavedEditor>,
    ) -> io::Result<Self> {
        if editor.is_empty() {
            editor = Self::legacy(db)?.unwrap_or_default();
        }
        let mut layouts = HashMap::new();
        for (code, saved) in editor {
            let kind = ReferenceKind::from_code(&code).ok_or(io::ErrorKind::InvalidData)?;
            let layout = Layout::restore(kind, &saved).ok_or(io::ErrorKind::InvalidData)?;
            layouts.insert(kind, layout);
        }
        Ok(Self {
            path: Some(db.to_owned()),
            layouts,
        })
    }

    pub(super) fn legacy_path(db: &Path) -> PathBuf {
        let mut name = db.as_os_str().to_owned();
        name.push(".editor-settings");
        name.into()
    }

    pub(super) fn legacy(db: &Path) -> io::Result<Option<BTreeMap<String, SavedEditor>>> {
        let Some(text) = config::legacy_text(&Self::legacy_path(db), 1024 * 1024)? else {
            return Ok(None);
        };
        let mut editor = BTreeMap::new();
        let bad = io::ErrorKind::InvalidData;
        for line in text.lines() {
            let mut parts = line.split('\t');
            let code = parts.next().ok_or(bad)?;
            let kind = ReferenceKind::from_code(code).ok_or(bad)?;
            let saved = SavedEditor {
                collapsed: parts.next().ok_or(bad)?.parse().map_err(|_| bad)?,
                show_empty: parts.next().ok_or(bad)?.parse().map_err(|_| bad)?,
                fields: parts.map(String::from).collect(),
            };
            let layout = Layout::restore(kind, &saved).ok_or(bad)?;
            if editor.insert(code.into(), layout.saved()).is_some() {
                return Err(bad.into());
            }
        }
        Ok(Some(editor))
    }

    pub(super) fn layout(&self, kind: ReferenceKind) -> Layout {
        self.layouts
            .get(&kind)
            .cloned()
            .unwrap_or_else(|| Layout::new(kind))
    }

    pub(super) fn change(
        &mut self,
        kind: ReferenceKind,
        update: impl FnOnce(&mut Layout),
    ) -> io::Result<()> {
        let layout = self
            .layouts
            .entry(kind)
            .or_insert_with(|| Layout::new(kind));
        update(layout);
        // Even when settings cannot be written, controls work for this session.
        let path = self.path.as_ref().ok_or(io::ErrorKind::InvalidData)?;
        config::update_library(path, |lib| {
            if lib.editor.is_empty() {
                lib.editor = Self::legacy(path)?.unwrap_or_default();
            }
            lib.editor.insert(kind.as_str().into(), layout.saved());
            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn field_order_visibility_and_collapse_survive_restart_per_type() -> Result<(), Box<dyn Error>>
    {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite");
        let mut settings = EditorSettings::load(&db);
        let kind = ReferenceKind::JournalArticle;
        let default = settings.layout(kind);
        assert!(default.offered().contains(&"affiliation"));
        settings.change(kind, |layout| {
            layout.collapsed = true;
            layout.show_empty = true;
            layout.fields.swap(0, 1);
            layout.fields[2].enabled = false;
        })?;
        let loaded = EditorSettings::load(&db);
        let layout = loaded.layout(kind);
        assert!(layout.collapsed && layout.show_empty);
        assert_eq!(layout.offered()[0], default.offered()[1]);
        assert!(!layout.offered().contains(&default.offered()[2]));
        assert_eq!(
            loaded.layout(ReferenceKind::Thesis),
            Layout::new(ReferenceKind::Thesis)
        );
        assert!(!db.exists());
        let path = config::library_path(&db);
        assert!(path.is_file());
        assert!(path.with_extension("toml.lock").is_file());
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 2);
        Ok(())
    }

    #[test]
    fn invalid_settings_are_never_overwritten() -> Result<(), Box<dyn Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite.editor-settings");
        std::fs::write(&path, "future format")?;
        let mut settings = EditorSettings::load(&dir.path().join("library.sqlite"));
        assert!(
            settings
                .change(ReferenceKind::Book, |layout| layout.collapsed = true)
                .is_err()
        );
        assert_eq!(std::fs::read_to_string(path)?, "future format");
        Ok(())
    }
}
