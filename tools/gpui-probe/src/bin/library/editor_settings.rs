//! Per-library presentation settings. Field values never enter this file.

use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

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
            show_empty: false,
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

    fn parse(line: &str) -> Option<(ReferenceKind, Self)> {
        let mut parts = line.split('\t');
        let kind = ReferenceKind::from_code(parts.next()?)?;
        let mut layout = Layout::new(kind);
        layout.collapsed = parts.next()?.parse().ok()?;
        layout.show_empty = parts.next()?.parse().ok()?;
        let mut remaining = std::mem::take(&mut layout.fields);
        for token in parts {
            let (key, enabled) = token
                .strip_prefix('-')
                .map_or((token, true), |key| (key, false));
            let index = remaining.iter().position(|field| field.key == key)?;
            let mut field = remaining.remove(index);
            field.enabled = enabled;
            layout.fields.push(field);
        }
        // Keep new standard fields available after an application update.
        layout.fields.extend(remaining);
        Some((kind, layout))
    }
}

#[derive(Default)]
pub(super) struct EditorSettings {
    path: Option<PathBuf>,
    layouts: HashMap<ReferenceKind, Layout>,
}

impl EditorSettings {
    pub(super) fn load(db: &Path) -> Self {
        let mut name = db.as_os_str().to_owned();
        name.push(".editor-settings");
        let path = PathBuf::from(name);
        let mut layouts = HashMap::new();
        match fs::read_to_string(&path) {
            Ok(text) => {
                for line in text.lines() {
                    let Some((kind, layout)) = Layout::parse(line) else {
                        return Self::default();
                    };
                    if layouts.insert(kind, layout).is_some() {
                        return Self::default();
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Self::default(),
        }
        Self {
            path: Some(path),
            layouts,
        }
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
        let directory = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        let mut file = tempfile::NamedTempFile::new_in(directory)?;
        for &kind in ReferenceKind::ALL {
            if let Some(layout) = self.layouts.get(&kind) {
                write!(
                    file,
                    "{}\t{}\t{}",
                    kind.as_str(),
                    layout.collapsed,
                    layout.show_empty
                )?;
                for field in &layout.fields {
                    write!(
                        file,
                        "\t{}{}",
                        if field.enabled { "" } else { "-" },
                        field.key
                    )?;
                }
                writeln!(file)?;
            }
        }
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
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
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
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
