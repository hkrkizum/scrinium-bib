//! Persistent, per-library table layout.
mod divider;
mod label_order;
pub(crate) use self::label_order::LabelMove;
use crate::config::{self, SavedColumn, SavedList};

use std::{
    io,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Column {
    pub name: &'static str,
    pub width: u16,
    pub visible: bool,
}

impl Column {
    pub(super) const MIN_WIDTH: u16 = 46;
    pub(super) const MAX_WIDTH: u16 = 440;
}

struct ColumnResize {
    name: &'static str,
    pointer: f32,
    initial: u16,
    preview: u16,
}

pub(super) struct Layout {
    pub columns: Vec<Column>,
    pub left: u16,
    pub right: u16,
    pub open: bool,
    path: PathBuf,
    drag: Option<Resize>,
    column_drag: Option<ColumnResize>,
    left_collapsed: bool,
    right_collapsed: bool,
    collection_order: Vec<i64>,
    tag_order: Vec<i64>,
}

// The saved width is a preference, independent of temporary window constraints.
const MIN_LEFT: u16 = 180;
const MIN_RIGHT: u16 = 360;
const DIVIDER: u16 = 8;
const TABLE_SPACE: u16 = 450;
pub(super) const RAIL: u16 = 44;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy)]
struct Panes {
    sidebar: bool,
    inspector: bool,
    left: u16,
    right: u16,
    budget: u16,
}

impl Panes {
    fn width(self, side: Side) -> u16 {
        match side {
            Side::Left => self.left,
            Side::Right => self.right,
        }
    }

    fn clamp(self, side: Side, size: u16) -> u16 {
        let (minimum, opposite) = match side {
            Side::Left => (MIN_LEFT, if self.inspector { self.right } else { 0 }),
            Side::Right => (MIN_RIGHT, if self.sidebar { self.left } else { 0 }),
        };
        size.clamp(minimum, self.budget.saturating_sub(opposite).max(minimum))
    }
}

struct Resize {
    side: Side,
    pointer: f32,
    origin: Panes,
    preview: u16,
}

const MAGIC: &str = "scrinium-list-v2";

impl Layout {
    #[cfg(test)]
    pub fn load(db: &Path) -> Self {
        config::library(db)
            .map(|lib| Self::from_list(db, lib.list))
            .unwrap_or_else(|_| Self::defaults(db))
    }

    pub(super) fn from_list(db: &Path, saved: Option<SavedList>) -> Self {
        saved
            .or_else(|| Self::legacy(db).ok().flatten())
            .and_then(|list| Self::restore(db, &list))
            .unwrap_or_else(|| Self::defaults(db))
    }

    /// Canonical column names are also the keys for saved views and captions.
    pub(super) fn default_columns() -> impl ExactSizeIterator<Item = Column> {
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

    /// New layouts use the canonical columns and the standard pane widths.
    pub(super) fn defaults(db: &Path) -> Self {
        let path = db.to_owned();
        Self {
            columns: Self::default_columns().collect(),
            left: 228,
            right: 396,
            open: false,
            drag: None,
            column_drag: None,
            path,
            left_collapsed: false,
            right_collapsed: false,
            collection_order: Vec::new(),
            tag_order: Vec::new(),
        }
    }

    pub(super) fn legacy_path(db: &Path) -> PathBuf {
        let mut name = db.as_os_str().to_owned();
        name.push(".list-settings");
        name.into()
    }

    pub(super) fn legacy(db: &Path) -> io::Result<Option<SavedList>> {
        let Some(text) = config::legacy_text(&Self::legacy_path(db), 4096)? else {
            return Ok(None);
        };
        let list = Self::parse(&text).ok_or(io::ErrorKind::InvalidData)?;
        let layout = Self::restore(db, &list).ok_or(io::ErrorKind::InvalidData)?;
        Ok(Some(layout.saved()))
    }

    fn parse(text: &str) -> Option<SavedList> {
        let mut words = text.split_whitespace();
        let version = words.next()?;
        let left = words.next()?.parse().ok()?;
        let right = words.next()?.parse().ok()?;
        let (left_collapsed, right_collapsed) = match version {
            "scrinium-list-v1" => (false, false),
            MAGIC => (words.next()?.parse().ok()?, words.next()?.parse().ok()?),
            _ => return None,
        };
        let mut columns = Vec::new();
        while let Some(name) = words.next() {
            columns.push(SavedColumn {
                name: name.into(),
                width: words.next()?.parse().ok()?,
                visible: words.next()?.parse().ok()?,
            });
        }
        Some(SavedList {
            left,
            right,
            left_collapsed,
            right_collapsed,
            collection_order: Vec::new(),
            tag_order: Vec::new(),
            columns,
        })
    }

    pub(super) fn restore(db: &Path, list: &SavedList) -> Option<Self> {
        let mut layout = Self::defaults(db);
        layout.left = list.left.max(MIN_LEFT);
        layout.right = list.right.max(MIN_RIGHT);
        layout.left_collapsed = list.left_collapsed;
        layout.right_collapsed = list.right_collapsed;
        layout.collection_order.clone_from(&list.collection_order);
        layout.tag_order.clone_from(&list.tag_order);
        let mut remaining = std::mem::take(&mut layout.columns);
        for saved in &list.columns {
            let mut column =
                remaining.remove(remaining.iter().position(|col| col.name == saved.name)?);
            column.width = saved.width.clamp(Column::MIN_WIDTH, Column::MAX_WIDTH);
            column.visible = saved.visible || column.name == "title";
            layout.columns.push(column);
        }
        layout.columns.extend(remaining);
        Some(layout)
    }

    /// Snapshot the committed layout, excluding any in-progress resize.
    pub(super) fn saved(&self) -> SavedList {
        SavedList {
            left: self.left,
            right: self.right,
            left_collapsed: self.left_collapsed,
            right_collapsed: self.right_collapsed,
            collection_order: self.collection_order.clone(),
            tag_order: self.tag_order.clone(),
            columns: self
                .columns
                .iter()
                .map(|c| SavedColumn {
                    name: c.name.into(),
                    width: c.width,
                    visible: c.visible,
                })
                .collect(),
        }
    }

    /// The header, body and settings read the same live width during a drag.
    pub(super) fn column_width(&self, column: &Column) -> u16 {
        self.column_drag
            .as_ref()
            .filter(|drag| drag.name == column.name)
            .map_or(column.width, |drag| drag.preview)
    }

    /// Identify the active column independently of its position in the list.
    pub(super) fn resizing_column(&self) -> Option<&'static str> {
        self.column_drag.as_ref().map(|drag| drag.name)
    }

    /// Remember the original width and window coordinate for the entire gesture.
    pub(super) fn start_column_resize(&mut self, name: &'static str, pointer: f32) {
        self.column_drag = self
            .columns
            .iter()
            .find(|col| col.visible && col.name == name)
            .map(|col| ColumnResize {
                name,
                pointer,
                initial: col.width,
                preview: col.width,
            });
    }

    /// Return whether the rounded preview width has changed.
    pub(super) fn drag_column_to(&mut self, pointer: f32) -> bool {
        let Some(drag) = &mut self.column_drag else {
            return false;
        };
        let delta = pointer - drag.pointer;
        let next = (f32::from(drag.initial) + delta).round() as u16;
        let previous = drag.preview;
        drag.preview = next.clamp(Column::MIN_WIDTH, Column::MAX_WIDTH);
        previous != drag.preview
    }

    /// Persist the release position or the last sample after a missed mouse-up.
    pub(super) fn finish_column_resize(&mut self, pointer: Option<f32>) -> io::Result<()> {
        if let Some(pointer) = pointer {
            self.drag_column_to(pointer);
        }
        if let Some(drag) = self.column_drag.take()
            && drag.preview != drag.initial
            && let Some(column) = self.columns.iter_mut().find(|col| col.name == drag.name)
        {
            column.width = drag.preview;
            self.save()?;
        }
        Ok(())
    }

    // Shrinking a window must never overwrite preferences. A hidden panel
    // reserves its rail, an open panel reserves its divider. Trash has no inspector.
    fn panes(&self, viewport: f32, narrow: bool, editor: bool, trash: bool) -> Panes {
        let sidebar = !self.left_collapsed && (trash || !narrow || !editor || self.right_collapsed);
        let inspector = !self.right_collapsed && !trash && (!narrow || editor);
        let left_space = if sidebar { DIVIDER } else { RAIL };
        let right_space = if trash {
            0
        } else if inspector {
            DIVIDER
        } else {
            RAIL
        };
        let budget = (viewport as u16).saturating_sub(TABLE_SPACE + left_space + right_space);
        // Keep the opposite pane still during the gesture, even when its
        // preferred width is larger than the space available in this window.
        let preferred = |side, saved| match &self.drag {
            Some(drag) if drag.side == side => drag.preview,
            Some(drag) => drag.origin.width(side),
            None => saved,
        };
        let mut panes = Panes {
            sidebar,
            inspector,
            budget,
            left: RAIL,
            right: if inspector { MIN_RIGHT } else { right_space },
        };
        if sidebar {
            panes.left = panes.clamp(Side::Left, preferred(Side::Left, self.left));
        }
        if inspector {
            panes.right = panes.clamp(Side::Right, preferred(Side::Right, self.right));
        }
        panes
    }

    fn set_collapsed(&mut self, side: Side, collapsed: bool) -> io::Result<()> {
        let old = match side {
            Side::Left => &mut self.left_collapsed,
            Side::Right => &mut self.right_collapsed,
        };
        if *old != collapsed {
            *old = collapsed;
            self.drag = None;
            self.save()?;
        }
        Ok(())
    }

    fn start_resize(&mut self, side: Side, pointer: f32, panes: Panes) {
        self.drag = Some(Resize {
            side,
            pointer,
            origin: panes,
            preview: panes.width(side),
        });
    }

    fn drag_to(&mut self, pointer: f32, panes: Panes) -> bool {
        let Some(drag) = &mut self.drag else {
            return false;
        };
        let delta = match drag.side {
            Side::Left => pointer - drag.pointer,
            Side::Right => drag.pointer - pointer,
        };
        let next = (f32::from(drag.origin.width(drag.side)) + delta).round() as u16;
        let previous = drag.preview;
        drag.preview = panes.clamp(drag.side, next);
        drag.preview != previous
    }

    fn set_width(&mut self, side: Side, width: u16) {
        match side {
            Side::Left => self.left = width,
            Side::Right => self.right = width,
        }
    }

    fn finish_resize(&mut self, pointer: Option<f32>, panes: Panes) -> io::Result<()> {
        if let Some(pointer) = pointer {
            self.drag_to(pointer, panes);
        }
        if let Some(drag) = self.drag.take()
            && drag.preview != drag.origin.width(drag.side)
        {
            self.set_width(drag.side, panes.clamp(drag.side, drag.preview));
            self.save()?;
        }
        Ok(())
    }

    pub fn save(&self) -> io::Result<()> {
        config::update_library(&self.path, |lib| {
            let mut next = self.saved();
            // A pane or column edit must not revert an order committed by
            // another window. Only move_label writes these two preferences.
            if let Some(latest) = lib.list.take() {
                next.collection_order = latest.collection_order;
                next.tag_order = latest.tag_order;
            } else {
                Self::legacy(&self.path)?;
                next.collection_order.clear();
                next.tag_order.clear();
            }
            lib.list = Some(next);
            Ok(())
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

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
        std::fs::write(config::library_path(&path), "invalid")?;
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
        assert_eq!(layout.panes(930., true, true, false).right, 428);
        assert_eq!(layout.panes(1110., false, false, false).right, 416);
        assert_eq!(layout.panes(1600., false, false, false).right, 800);
        assert_eq!(layout.panes(300., true, true, false).right, 360);
        Ok(())
    }

    #[test]
    fn resizing_previews_without_writing_until_release_and_honors_the_final_position()
    -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("drag.sqlite3");
        let mut layout = Layout::load(&db);
        let limit = layout.panes(1600., false, false, false);
        layout.start_resize(Side::Right, 1200., limit);
        assert!(layout.drag_to(1000., limit));
        assert_eq!(layout.panes(1600., false, false, false).right, 596);
        assert_eq!(Layout::load(&db).right, 396);
        layout.drag_to(-10., limit);
        assert_eq!(layout.panes(1600., false, false, false).right, 906);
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
        let limit = layout.panes(930., true, true, false);
        layout.start_resize(Side::Right, 450., limit);
        layout.finish_resize(Some(450.), limit)?;
        assert_eq!(layout.right, 780);
        layout.start_resize(Side::Right, 450., limit);
        layout.drag_to(480., limit);
        layout.finish_resize(None, limit)?;
        assert_eq!(Layout::load(&db).right, 398);
        assert!(layout.drag.is_none());
        Ok(())
    }

    #[test]
    fn version_one_layout_migrates_on_change_and_remembers_independent_rails() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("legacy");
        let settings = Layout::legacy_path(&db);
        let original = "scrinium-list-v1 242 510\nyear 110 true\nkey 156 false\n";
        fs::write(&settings, original)?;
        let mut layout = Layout::load(&db);
        assert_eq!(fs::read_to_string(&settings)?, original);
        assert_eq!((layout.left, layout.right), (242, 510));
        assert_eq!(layout.columns[0].name, "year");
        assert_eq!(layout.columns[0].width, 110);
        assert!(layout.panes(1500., false, false, false).sidebar);
        layout.set_collapsed(Side::Left, true)?;
        let mut layout = Layout::load(&db);
        let wide = layout.panes(1500., false, false, false);
        assert!(!wide.sidebar && wide.inspector);
        layout.set_collapsed(Side::Right, true)?;
        let mut layout = Layout::load(&db);
        let both = layout.panes(1500., false, false, false);
        assert!(!both.sidebar && !both.inspector);
        layout.set_collapsed(Side::Left, false)?;
        let layout = Layout::load(&db);
        let wide = layout.panes(1500., false, false, false);
        assert!(wide.sidebar && !wide.inspector);
        assert_eq!((layout.left, layout.right), (242, 510));
        assert_eq!(layout.columns[0].width, 110);
        assert_eq!(fs::read_to_string(&settings)?, original);
        assert!(config::library_path(&db).exists());
        Ok(())
    }

    #[test]
    fn dragging_left_grows_to_the_right_and_preserves_the_inspector() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("left");
        let mut layout = Layout::load(&db);
        let (viewport, narrow, editor, trash) = (1500., false, false, false);
        let panes = layout.panes(viewport, narrow, editor, trash);
        layout.start_resize(Side::Left, 228., panes);
        assert!(layout.drag_to(370., panes));
        let preview = layout.panes(viewport, narrow, editor, trash);
        assert_eq!((preview.left, preview.right), (370, 396));
        assert_eq!(Layout::load(&db).left, 228);
        layout.finish_resize(Some(1900.), preview)?;
        let layout = Layout::load(&db);
        assert_eq!((layout.left, layout.right), (638, 396));
        Ok(())
    }

    #[test]
    fn narrow_windows_use_rails_without_changing_wide_preferences() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut layout = Layout::load(&dir.path().join("small"));
        layout.left = 700;
        layout.right = 900;
        let browse = layout.panes(930., true, false, false);
        assert!(browse.sidebar && !browse.inspector);
        assert_eq!(browse.left + RAIL + 8, 480);
        let edit = layout.panes(930., true, true, false);
        assert!(!edit.sidebar && edit.inspector);
        assert_eq!(edit.right + RAIL + 8, 480);
        let trash = layout.panes(930., true, true, true);
        assert!(trash.sidebar && !trash.inspector);
        assert_eq!(trash.left, 472);
        let wide = layout.panes(1110., false, true, false);
        assert!(wide.sidebar && wide.inspector);
        assert!(wide.left >= 180 && wide.right >= 360);
        assert_eq!(wide.left + wide.right + 16, 660);
        assert_eq!((layout.left, layout.right), (700, 900));
        Ok(())
    }

    #[test]
    fn a_temporarily_clamped_inspector_does_not_follow_a_left_drag() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let mut layout = Layout::load(&dir.path().join("drag"));
        layout.right = 800;
        let initial = layout.panes(1110., false, false, false);
        layout.start_resize(Side::Left, 228., initial);
        layout.drag_to(185., initial);
        let smaller = layout.panes(1110., false, false, false);
        assert_eq!((smaller.left, smaller.right), (185, 416));
        layout.finish_resize(Some(228.), smaller)?;
        assert_eq!((layout.left, layout.right), (228, 800));
        assert!(!config::library_path(&layout.path).exists());
        Ok(())
    }
}
