//! Persistent, per-library table layout.
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Column {
    pub name: &'static str,
    pub width: u16,
    pub visible: bool,
}

pub(super) struct Layout {
    pub columns: Vec<Column>,
    pub left: u16,
    pub right: u16,
    pub open: bool,
    path: PathBuf,
}

const MAGIC: &str = "scrinium-list-v1";

impl Layout {
    pub fn load(db: &Path) -> Self {
        let mut name = db.as_os_str().to_owned();
        name.push(".list-settings");
        let path = PathBuf::from(name);
        let columns = [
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
        .map(|(name, width, visible)| Column {
            name,
            width,
            visible,
        })
        .to_vec();
        let defaults = Self {
            columns,
            left: 228,
            right: 396,
            open: false,
            path,
        };
        if let Ok(meta) = defaults.path.symlink_metadata()
            && meta.is_file()
            && meta.len() < 4096
            && let Ok(text) = fs::read_to_string(&defaults.path)
            && let Some(layout) = defaults.parse(&text)
        {
            return layout;
        }
        defaults
    }
    fn parse(&self, text: &str) -> Option<Self> {
        let mut words = text.split_whitespace();
        if words.next()? != MAGIC {
            return None;
        }
        let left = words.next()?.parse::<u16>().ok()?.clamp(180, 280);
        let right = words.next()?.parse::<u16>().ok()?.clamp(360, 500);
        let mut remaining = self.columns.clone();
        let mut columns = Vec::new();
        while let Some(name) = words.next() {
            let mut column = remaining.remove(remaining.iter().position(|col| col.name == name)?);
            column.width = words.next()?.parse::<u16>().ok()?.clamp(46, 440);
            column.visible = words.next()?.parse::<bool>().ok()? || column.name == "title";
            columns.push(column);
        }
        columns.extend(remaining);
        Some(Self {
            columns,
            left,
            right,
            open: false,
            path: self.path.clone(),
        })
    }
    pub fn save(&self) -> io::Result<()> {
        let mut text = format!("{MAGIC} {} {}\n", self.left, self.right);
        for c in &self.columns {
            text.push_str(&format!("{} {} {}\n", c.name, c.width, c.visible));
        }
        if self.path.try_exists()? {
            let meta = self.path.symlink_metadata()?;
            if !meta.is_file()
                || meta.len() > 4096
                || self.parse(&fs::read_to_string(&self.path)?).is_none()
            {
                return Err(io::ErrorKind::InvalidData.into());
            }
        }
        let mut f = tempfile::NamedTempFile::new_in(
            self.path.parent().ok_or(io::ErrorKind::InvalidInput)?,
        )?;
        f.write_all(text.as_bytes())?;
        f.persist(&self.path)?;
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn publication_and_pdf_columns_are_visible_on_first_launch() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let layout = Layout::load(&dir.path().join("new.sqlite3"));
        for field in ["type", "pdf", "volume", "issue", "pages"] {
            assert!(
                layout
                    .columns
                    .iter()
                    .any(|column| column.name == field && column.visible),
                "missing {field}"
            );
            assert_ne!(crate::label(field), field);
        }
        Ok(())
    }

    #[test]
    fn columns_and_pane_widths_survive_restart_but_bad_settings_do_not_replace_defaults()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("library.sqlite3");
        let mut layout = Layout::load(&path);
        layout.left = 204;
        layout.right = 440;
        layout.columns.swap(0, 2);
        layout.columns[0].width = 94;
        layout.columns[2].visible = false;
        layout.save()?;
        let loaded = Layout::load(&path);
        assert_eq!(loaded.left, 204);
        assert_eq!(loaded.right, 440);
        assert_eq!(loaded.columns, layout.columns);
        std::fs::write(&layout.path, "invalid")?;
        let defaults = Layout::load(&path);
        assert_eq!(defaults.left, 228);
        assert!(defaults.save().is_err());
        Ok(())
    }
}
