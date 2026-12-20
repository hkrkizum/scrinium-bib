//! Persistent, per-library table layout.
mod divider;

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
    drag: Option<Resize>,
}

// The saved width is a preference, independent of temporary window constraints.
const MIN_RIGHT: u16 = 360;
const DIVIDER: f32 = 8.;
const TABLE_SPACE: f32 = 450.;

struct Resize {
    pointer: f32,
    initial: u16,
    preview: u16,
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
            drag: None,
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
        let right = words.next()?.parse::<u16>().ok()?.max(MIN_RIGHT);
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
            drag: None,
            path: self.path.clone(),
        })
    }
    fn right_limit(&self, viewport: f32, sidebar: bool) -> u16 {
        let left = if sidebar { f32::from(self.left) } else { 0. };
        ((viewport - left - TABLE_SPACE - DIVIDER) as u16).max(MIN_RIGHT)
    }

    fn fitted_right(&self, limit: u16) -> u16 {
        self.drag
            .as_ref()
            .map_or(self.right, |d| d.preview)
            .min(limit)
    }

    fn start_resize(&mut self, pointer: f32, limit: u16) {
        let initial = self.fitted_right(limit);
        self.drag = Some(Resize {
            pointer,
            initial,
            preview: initial,
        });
    }

    fn drag_to(&mut self, pointer: f32, limit: u16) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        let next = (f32::from(drag.initial) + drag.pointer - pointer).round() as u16;
        let previous = drag.preview;
        drag.preview = next.clamp(MIN_RIGHT, limit);
        drag.preview != previous
    }

    fn finish_resize(&mut self, pointer: Option<f32>, limit: u16) -> io::Result<()> {
        if let Some(pointer) = pointer {
            self.drag_to(pointer, limit);
        }
        if let Some(drag) = self.drag.take()
            && drag.preview != drag.initial
        {
            self.right = drag.preview.min(limit);
            self.save()?;
        }
        Ok(())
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

    #[test]
    fn right_pane_preserves_table_space_and_restores_wide_preferences() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("width.sqlite3");
        let mut layout = Layout::load(&db);
        layout.right = 800;
        layout.save()?;
        let layout = Layout::load(&db);
        assert_eq!(layout.right, 800);
        assert_eq!(layout.fitted_right(layout.right_limit(930., false)), 472);
        assert_eq!(layout.fitted_right(layout.right_limit(1110., true)), 424);
        assert_eq!(layout.fitted_right(layout.right_limit(1600., true)), 800);
        assert_eq!(layout.right_limit(300., true), 360);
        Ok(())
    }

    #[test]
    fn resizing_previews_without_writing_until_release_and_honors_the_final_position()
    -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("drag.sqlite3");
        let mut layout = Layout::load(&db);
        let limit = layout.right_limit(1600., true);
        layout.start_resize(1200., limit);
        assert!(layout.drag_to(1000., limit));
        assert_eq!(layout.fitted_right(limit), 596);
        assert_eq!(Layout::load(&db).right, 396);
        layout.drag_to(-10., limit);
        assert_eq!(layout.fitted_right(limit), 914);
        layout.finish_resize(Some(1700.), limit)?;
        assert_eq!(Layout::load(&db).right, 360);
        assert!(!layout.drag_to(100., limit));
        assert!(layout.drag.is_none());
        Ok(())
    }

    #[test]
    fn dragging_starts_at_visible_width_and_recovers_a_missed_release() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("clamp.sqlite3");
        let mut layout = Layout::load(&db);
        layout.right = 780;
        layout.save()?;
        let limit = layout.right_limit(930., false);
        layout.start_resize(450., limit);
        layout.finish_resize(Some(450.), limit)?;
        assert_eq!(layout.right, 780);
        layout.start_resize(450., limit);
        layout.drag_to(480., limit);
        layout.finish_resize(None, limit)?;
        assert_eq!(Layout::load(&db).right, 442);
        assert!(layout.drag.is_none());
        Ok(())
    }
}
