//! Explicit jumps use the selected unit; background refreshes use a stable ID.
use crate::ui::{pagination, selection::Selection};
use gpui::ScrollStrategy;
use reference_domain::ReferenceId;
use std::ops::Range;

impl super::Table {
    /// Update the expected range before rendering, without shifting the range
    /// for a click on an already visible row.
    pub(super) fn jump(&mut self, index: usize, strategy: ScrollStrategy, checks: &mut Selection) {
        if strategy == ScrollStrategy::Nearest && self.visible.contains(&index) {
            return;
        }
        let len = self.visible.len().max(1);
        let mut start = if strategy == ScrollStrategy::Nearest && index >= self.visible.end {
            (index + 1).saturating_sub(len)
        } else {
            index
        };
        let mut end = self.ids.len();
        if self.paged {
            let size = pagination::PAGE_SIZE as usize;
            let page = index / size * size;
            start = start.max(page);
            end = end.min(page + size);
        }
        self.move_viewport(start..end.min(start + len), checks);
    }

    /// Apply the same safety boundary to jumps and measured scroll positions.
    /// A jump within the cache may trigger neither a new paint range nor a DB reply.
    pub(crate) fn move_viewport(&mut self, range: Range<usize>, checks: &mut Selection) -> bool {
        if self.visible == range {
            return false;
        }
        if self.paged {
            let size = pagination::PAGE_SIZE as usize;
            if self.visible.start / size != range.start / size {
                checks.clear();
            }
        } else {
            let shown = self.ids.get(range.clone()).unwrap_or_default();
            checks.checked.retain(|id| shown.contains(id));
            checks.cancel_delete();
        }
        self.visible = range;
        true
    }

    /// A keyboard selection may remain in the cache after scrolling out of view.
    pub(super) fn space_target(&self, current: usize) -> Option<ReferenceId> {
        self.get(current)
            .filter(|_| self.visible.contains(&current))
            .map(|row| row.id)
    }
}

/// Capture the top work independently of the keyboard selection.
#[derive(Clone, Copy)]
pub(crate) struct Anchor {
    id: ReferenceId,
    position: usize,
}

impl Anchor {
    /// Remember a loaded position, including positions reached by the wheel.
    pub(crate) fn capture(ids: &[ReferenceId], position: usize) -> Option<Self> {
        ids.get(position).map(|&id| Self { id, position })
    }

    /// A deleted or filtered work yields its previous bounded rank.
    pub(crate) fn resolve(self, ids: &[ReferenceId]) -> usize {
        ids.iter()
            .position(|id| *id == self.id)
            .unwrap_or_else(|| self.position.min(ids.len().saturating_sub(1)))
    }
}

/// Use the same hint for startup, preference changes and the in-list switch.
pub(crate) fn jump_hint(paged: bool) -> &'static str {
    if paged { "page-number" } else { "rank" }
}

/// Convert the current visible unit to a zero-based offset.
pub(crate) fn jump_target(paged: bool, text: &str, total: u64) -> Option<u32> {
    if paged {
        pagination::offset_for_page(text, total)
    } else {
        pagination::offset_for_rank(text, total)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::table::Table;
    use reference_application::{ListPdf, ListRow, TrashEntry};
    use reference_domain::ReferenceKind;

    fn trash_table() -> (Table, Selection) {
        let mut table = Table {
            ids: (1..=100).map(ReferenceId).collect(),
            visible: 0..14,
            ready: true,
            ..Table::default()
        };
        let mut checks = Selection::default();
        let first = table.ids[0];
        table.picks.pick(&table.ids, 0, false, false);
        checks.refresh(
            [first],
            vec![],
            vec![TrashEntry {
                work_id: first,
                id: 12,
            }],
        );
        checks.set(first, true);
        checks.request_delete();
        assert!(checks.confirming_delete());
        (table, checks)
    }

    #[test]
    fn a_jump_inside_the_cache_revokes_hidden_checks_before_the_next_paint() {
        let (mut table, mut checks) = trash_table();
        let cached = table.request();
        table.jump(29, ScrollStrategy::Top, &mut checks);
        assert_eq!(cached, table.request());
        assert!(checks.checked.is_empty());
        assert!(checks.confirm_delete().is_none());
        assert_eq!(table.picks.ids(), [ReferenceId(1)]);
        assert!(!table.move_viewport(29..43, &mut checks));
    }

    #[test]
    fn paged_checks_survive_local_scrolling_but_never_cross_a_page_boundary() {
        let (mut table, mut checks) = trash_table();
        table.paged = true;
        table.move_viewport(18..32, &mut checks);
        assert!(checks.checked.contains(&ReferenceId(1)));
        table.pending = true;
        table.jump(50, ScrollStrategy::Nearest, &mut checks);
        assert_eq!(table.visible, 50..64);
        assert!(checks.checked.is_empty());
        assert!(!checks.confirming_delete());
    }

    #[test]
    fn selecting_inside_the_view_preserves_checks_and_overlapping_scroll_keeps_visible_ones() {
        let (mut table, mut checks) = trash_table();
        checks.set(ReferenceId(5), true);
        table.jump(9, ScrollStrategy::Nearest, &mut checks);
        assert_eq!(table.visible, 0..14);
        assert_eq!(checks.checked.len(), 2);
        table.jump(14, ScrollStrategy::Nearest, &mut checks);
        assert_eq!(table.visible, 1..15);
        assert_eq!(checks.checked, [ReferenceId(5)].into());
    }

    #[test]
    fn space_cannot_check_an_offscreen_row_even_when_cached() {
        let (mut table, mut checks) = trash_table();
        let row = ListRow {
            id: ReferenceId(1),
            kind: ReferenceKind::Book,
            pdf: ListPdf::None,
            key: String::new(),
            title: String::new(),
            year: String::new(),
            author: String::new(),
            container: String::new(),
            volume: String::new(),
            issue: String::new(),
            pages: String::new(),
            doi: String::new(),
            pmid: String::new(),
            labels: vec![],
            trash: None,
        };
        assert!(table.window.merge(
            &table.ids,
            0..1,
            reference_application::ListChunk {
                rows: vec![row],
                revision: (1, 0)
            }
        ));
        assert_eq!(table.space_target(0), Some(ReferenceId(1)));
        assert_eq!(table.space_target(1), None);
        table.move_viewport(29..43, &mut checks);
        assert!(table.get(0).is_some());
        assert_eq!(table.space_target(0), None);
    }

    #[test]
    fn the_placeholder_and_jump_unit_always_match() {
        for (paged, key, target) in [(true, "page-number", 50), (false, "rank", 1)] {
            assert_eq!(jump_hint(paged), key);
            assert_eq!(jump_target(paged, "2", 100_000), Some(target));
            assert_eq!(jump_target(paged, "0", 100_000), None);
        }
    }

    #[test]
    fn passive_refresh_preserves_the_top_id_even_after_a_large_import() -> Result<(), &'static str>
    {
        let mut ids: Vec<_> = (1..=100_000).map(ReferenceId).collect();
        let anchor = Anchor::capture(&ids, 49_999).ok_or("no anchor")?;
        assert_eq!(anchor.resolve(&ids), 49_999);
        ids.insert(0, ReferenceId(100_001));
        assert_eq!(anchor.resolve(&ids), 50_000);
        assert_eq!(ids[anchor.resolve(&ids)], ReferenceId(50_000));
        Ok(())
    }

    #[test]
    fn a_removed_anchor_clamps_to_an_existing_position_or_zero() -> Result<(), &'static str> {
        let ids = [ReferenceId(72), ReferenceId(31), ReferenceId(42)];
        let anchor = Anchor::capture(&ids, 2).ok_or("no anchor")?;
        assert_eq!(anchor.resolve(&ids[..2]), 1);
        assert_eq!(anchor.resolve(&[]), 0);
        assert!(Anchor::capture(&ids, 3).is_none());
        Ok(())
    }
}
