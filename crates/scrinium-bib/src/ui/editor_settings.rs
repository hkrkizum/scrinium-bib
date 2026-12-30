//! Per-library presentation settings. Field values never enter this file.

use std::{
    collections::{BTreeMap, HashMap},
    io,
    path::{Path, PathBuf},
};

use crate::config::{self, SavedEditor};
use reference_domain::ReferenceKind;

pub(crate) use crate::config::editor::Layout;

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
            editor = config::legacy::editor(db)?.unwrap_or_default();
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
                lib.editor = config::legacy::editor(path)?.unwrap_or_default();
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
