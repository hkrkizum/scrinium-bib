//! Manual sidebar ordering, independent of the bibliography's sort rules.
use super::{Layout, config};
use reference_domain::{Label, LabelKind};
use std::{collections::HashMap, io};

/// Move within one label kind or switch that section back to name order.
#[derive(Clone, Copy, Debug)]
pub(crate) enum LabelMove {
    First,
    Up,
    Down,
    Last,
    Reset,
}

impl Layout {
    fn order(&self, kind: LabelKind) -> &[i64] {
        match kind {
            LabelKind::Collection => &self.collection_order,
            LabelKind::Tag => &self.tag_order,
        }
    }

    /// Apply once per index snapshot. Missing IDs never create rows, and new
    /// labels follow the known ones in the database's usual name order.
    pub(crate) fn order_labels(&self, items: &mut [Label]) {
        let mut ranks = HashMap::new();
        for kind in [LabelKind::Collection, LabelKind::Tag] {
            for (rank, &id) in self.order(kind).iter().enumerate() {
                ranks.insert((kind, id), rank);
            }
        }
        let rank = |label: &Label| {
            ranks
                .get(&(label.kind, label.id.0))
                .copied()
                .unwrap_or(usize::MAX)
        };
        items.sort_unstable_by(|a, b| {
            a.kind
                .cmp(&b.kind)
                .then_with(|| rank(a).cmp(&rank(b)))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
    }

    fn next_order(&self, items: &[Label], item: &Label, command: LabelMove) -> Option<Vec<i64>> {
        if !items.contains(item) {
            return None;
        }
        let mut ids: Vec<_> = items
            .iter()
            .filter(|l| l.kind == item.kind)
            .map(|l| l.id.0)
            .collect();
        let at = ids.iter().position(|&id| id == item.id.0)?;
        let to = match command {
            LabelMove::First => 0,
            LabelMove::Up => at.checked_sub(1)?,
            LabelMove::Down => at + 1,
            LabelMove::Last => ids.len() - 1,
            LabelMove::Reset => return (!self.order(item.kind).is_empty()).then(Vec::new),
        };
        if to == at || to >= ids.len() {
            return None;
        }
        ids.remove(at);
        ids.insert(to, item.id.0);
        Some(ids)
    }

    /// Disable missing labels, no-op moves and boundaries in the menu.
    pub(crate) fn can_move_label(&self, items: &[Label], item: &Label, command: LabelMove) -> bool {
        self.next_order(items, item, command).is_some()
    }

    /// Commit just the affected section before updating either sidebar.
    pub(crate) fn move_label(
        &mut self,
        items: &mut [Label],
        item: &Label,
        command: LabelMove,
    ) -> io::Result<()> {
        let Some(next) = self.next_order(items, item, command) else {
            return Ok(());
        };
        config::update_library(&self.path, |lib| {
            if lib.list.is_none() {
                config::legacy::list(&self.path)?;
            }
            let list = lib.list.get_or_insert_with(|| self.saved());
            let disk = match item.kind {
                LabelKind::Collection => &mut list.collection_order,
                LabelKind::Tag => &mut list.tag_order,
            };
            if disk != self.order(item.kind) {
                return Err(io::Error::other("sidebar order has changed"));
            }
            disk.clone_from(&next);
            Ok(())
        })?;
        match item.kind {
            LabelKind::Collection => self.collection_order = next,
            LabelKind::Tag => self.tag_order = next,
        }
        self.order_labels(items);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{
        LabelMove::{Down, First, Last, Reset, Up},
        *,
    };
    use crate::config;
    use reference_domain::{
        LabelId,
        LabelKind::{Collection, Tag},
    };
    use std::fs;

    fn labels() -> Vec<Label> {
        [
            (1, Collection, "A"),
            (2, Collection, "B"),
            (3, Tag, "A"),
            (4, Tag, "B"),
            (5, Tag, "C"),
        ]
        .into_iter()
        .map(|(id, kind, name)| Label {
            id: LabelId(id),
            kind,
            name: name.into(),
        })
        .collect()
    }

    fn ids(items: &[Label]) -> Vec<i64> {
        items.iter().map(|item| item.id.0).collect()
    }

    #[test]
    fn moves_stay_in_one_section_and_reset_only_that_section() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let mut layout = Layout::load(&db);
        let mut items = labels();
        let (group, tag) = (items[0].clone(), items[2].clone());
        assert!(!layout.can_move_label(&items, &tag, Up));
        assert!(!layout.can_move_label(&items, &tag, Reset));
        assert!(layout.can_move_label(&items, &tag, Down));
        layout.move_label(&mut items, &tag, Down)?;
        assert_eq!(ids(&items), [1, 2, 4, 3, 5]);
        layout.move_label(&mut items, &tag, Last)?;
        assert_eq!(ids(&items), [1, 2, 4, 5, 3]);
        assert!(!layout.can_move_label(&items, &tag, Down));
        layout.move_label(&mut items, &group, Last)?;
        layout.move_label(&mut items, &tag, First)?;
        assert_eq!(ids(&items), [2, 1, 3, 4, 5]);
        layout.move_label(&mut items, &tag, Last)?;
        layout.move_label(&mut items, &tag, Up)?;
        assert_eq!(ids(&items), [2, 1, 4, 3, 5]);
        layout.move_label(&mut items, &tag, Reset)?;
        assert_eq!(ids(&items), [2, 1, 3, 4, 5]);
        assert!(!layout.can_move_label(&items, &tag, Reset));
        assert!(layout.can_move_label(&items, &group, Reset));
        Ok(())
    }

    #[test]
    fn manual_order_survives_restart_rename_and_deletion_then_appends_new_labels() -> io::Result<()>
    {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let mut layout = Layout::load(&db);
        layout.save()?;
        let original = fs::read(config::library_path(&db))?;
        let mut items = labels();
        let tag = items[4].clone();
        layout.move_label(&mut items, &tag, First)?;
        assert_eq!(ids(&items), [1, 2, 5, 3, 4]);
        assert_eq!(
            fs::read(dir.path().join("library.toml.before-sidebar-order"))?,
            original
        );
        layout.left = 304;
        layout.save()?;
        let mut restored = Layout::load(&db);
        assert_eq!(restored.left, 304);
        let mut changed = labels();
        changed[4].name = "Z".into();
        changed.remove(3);
        changed.insert(
            2,
            Label {
                id: LabelId(6),
                kind: Tag,
                name: "0".into(),
            },
        );
        let mut other = changed.clone();
        restored.order_labels(&mut changed);
        assert_eq!(ids(&changed), [1, 2, 5, 3, 6]);
        assert!(!restored.can_move_label(&changed, &tag, Last));
        let renamed = changed[2].clone();
        restored.move_label(&mut changed, &renamed, Reset)?;
        assert_eq!(ids(&changed), [1, 2, 6, 3, 5]);
        Layout::load(&dir.path().join("other.sqlite3")).order_labels(&mut other);
        assert_eq!(other, changed);
        Ok(())
    }

    #[test]
    fn stale_window_resizing_preserves_the_newer_sidebar_and_vice_versa() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let mut first = Layout::load(&db);
        let mut second = Layout::load(&db);
        let mut items = labels();
        let tag = items[4].clone();
        first.move_label(&mut items, &tag, First)?;
        second.columns[1].width = 200;
        second.save()?;
        let saved = Layout::load(&db);
        assert_eq!(saved.tag_order, [5, 3, 4]);
        assert_eq!(saved.columns[1].width, 200);
        first.move_label(&mut items, &tag, Down)?;
        let saved = Layout::load(&db);
        assert_eq!(saved.columns[1].width, 200);
        assert_eq!(saved.tag_order, [3, 5, 4]);
        assert!(second.move_label(&mut labels(), &tag, First).is_err());
        assert_eq!(Layout::load(&db).tag_order, [3, 5, 4]);
        Ok(())
    }

    #[test]
    fn sidebar_order_survives_both_snapshot_formats() -> Result<(), Box<dyn std::error::Error>> {
        use reference_application::LabelStore;
        use crate::services::operations::fixtures::SqliteStore;

        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let mut store = SqliteStore::open(&db)?;
        let mut layout = Layout::load(&db);
        for kind in [Collection, Tag] {
            store.create_label(kind, "A")?;
            let second = store.create_label(kind, "B")?;
            layout.move_label(&mut store.labels()?, &second, First)?;
        }
        for mode in ["automatic", "full"] {
            let backup = dir.path().join(mode);
            if mode == "automatic" {
                store.automatic_backup(&backup)?;
            } else {
                store.full_backup(&backup, false, |_, _| {})?;
            }
            let restored = dir.path().join(format!("restored-{mode}"));
            SqliteStore::restore_snapshot(&backup, &restored, &Default::default())?;
            let db = restored.join("library.sqlite3");
            let mut items = SqliteStore::open_existing(&db)?.labels()?;
            Layout::load(&db).order_labels(&mut items);
            assert_eq!(ids(&items), [2, 1, 4, 3]);
        }
        Ok(())
    }

    #[test]
    fn failure_to_write_never_changes_visible_or_saved_order() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let mut layout = Layout::load(&db);
        let mut items = labels();
        let tag = items[4].clone();
        fs::write(config::library_path(&db), "invalid")?;
        assert!(layout.move_label(&mut items, &tag, First).is_err());
        assert_eq!(items, labels());
        assert!(!layout.can_move_label(&items, &tag, Reset));
        assert_eq!(fs::read_to_string(config::library_path(&db))?, "invalid");
        Ok(())
    }
}
