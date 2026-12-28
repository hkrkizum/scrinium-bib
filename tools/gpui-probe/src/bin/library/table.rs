//! Ordered IDs are lightweight. Only the viewport and adjacent rows carry display data.
mod columns;
mod horizontal;
mod position;

pub(super) use self::position::{Anchor, jump_hint, jump_target};

use crate::{LibraryView, pagination::PAGE_SIZE, style_clipboard, worker::Command};
use gpui::{App, Context, Focusable, KeyDownEvent, ScrollStrategy, Window};
use reference_application::ListRow;
use reference_domain::ReferenceId;
use std::{collections::HashSet, ops::Range};

pub(super) fn prefetch(position: usize, total: usize) -> Range<usize> {
    let block = PAGE_SIZE as usize;
    let base = position / block * block;
    base.saturating_sub(block)..total.min(base + 2 * block)
}

pub(super) fn move_to(key: &str, current: usize, total: usize, step: usize) -> Option<usize> {
    let last = total.checked_sub(1)?;
    let next = match key {
        "up" => current.saturating_sub(1),
        "down" => current.saturating_add(1),
        "pageup" => current.saturating_sub(step),
        "pagedown" => current.saturating_add(step),
        "home" => 0,
        "end" => last,
        _ => return None,
    };
    Some(next.min(last))
}

pub(super) fn citation(keys: &[String]) -> String {
    format!("[@{}]", keys.join("; @"))
}

#[derive(Default)]
pub(super) struct Picks {
    pub ids: Vec<ReferenceId>,
    anchor: Option<ReferenceId>,
    members: HashSet<ReferenceId>,
}

impl Picks {
    pub fn contains(&self, id: ReferenceId) -> bool {
        self.members.contains(&id)
    }

    pub fn pick(&mut self, ids: &[ReferenceId], pos: usize, extend: bool, toggle: bool) {
        let Some(&target) = ids.get(pos) else {
            return;
        };
        if !toggle {
            self.ids.clear();
            self.members.clear();
        }
        if extend
            && let Some(anchor) = self
                .anchor
                .and_then(|id| ids.iter().position(|entry| *entry == id))
        {
            let range = anchor.min(pos)..=anchor.max(pos);
            for index in range {
                let id = ids[if anchor <= pos {
                    index
                } else {
                    anchor - (index - pos)
                }];
                if self.members.insert(id) {
                    self.ids.push(id);
                }
            }
        } else {
            self.anchor = Some(target);
            if self.members.insert(target) {
                self.ids.push(target);
            } else {
                self.members.remove(&target);
                self.ids.retain(|id| *id != target);
            }
        }
        self.compact();
    }

    pub fn retain(&mut self, ids: &[ReferenceId]) {
        if self.ids.is_empty() {
            return;
        }
        // The common single-row case needs no allocation. For a range, hash
        // only matching picks instead of duplicating the entire result set.
        if self.ids.len() == 1 {
            self.members.retain(|id| ids.contains(id));
        } else {
            self.members = ids
                .iter()
                .copied()
                .filter(|id| self.members.contains(id))
                .collect();
        }
        self.ids.retain(|id| self.members.contains(id));
        // A toggled-off anchor can still start the next Shift selection.
        self.anchor = self
            .anchor
            .filter(|id| self.members.contains(id) || ids.contains(id));
        self.compact();
    }

    fn compact(&mut self) {
        // Keep headroom for nearby Shift selections, but release large ranges.
        let limit = self.ids.len().max(64).saturating_mul(4);
        if self.ids.capacity() > limit {
            self.ids.shrink_to_fit();
        }
        if self.members.capacity() > limit {
            self.members.shrink_to_fit();
        }
    }
}

#[derive(Default)]
pub(super) struct Table {
    pub source_revision: u64,
    pub reordering: bool,
    pub anchor: Option<Anchor>,
    pub ids: Vec<ReferenceId>,
    pub horizontal: horizontal::Horizontal,
    pub rows: Vec<ListRow>,
    pub start: usize,
    pub visible: Range<usize>,
    pub pending: bool,
    pub ready: bool,
    pub picks: Picks,
    pub paged: bool,
    pub notice: Option<&'static str>,
}

impl Table {
    pub(super) fn restart(&mut self, generation: &mut u64, reordered: bool) {
        *generation += 1;
        self.reordering = reordered && self.scope_ready();
        self.ready = false;
        if !reordered {
            self.source_revision = *generation;
        }
    }
    /// Reordering keeps the filters, labels and source valid for a saved view
    /// or citation. Row positions still require a completed index.
    pub(super) fn scope_ready(&self) -> bool {
        self.ready || self.reordering
    }
    pub fn current(&self) -> Option<&Self> {
        self.ready.then_some(self)
    }
    pub fn total(&self) -> u64 {
        self.ids.len() as u64
    }
    pub fn rank(&self, id: ReferenceId) -> Option<usize> {
        self.ids.iter().position(|entry| *entry == id)
    }
    pub fn get(&self, i: usize) -> Option<&ListRow> {
        self.rows.get(i.checked_sub(self.start)?)
    }
    /// A fast jump may supersede a request without changing the search generation.
    pub fn wanted(&self, start: usize, count: usize) -> bool {
        self.request() == Some(start..start + count)
    }

    pub fn request(&self) -> Option<Range<usize>> {
        if !self.ready || self.pending || self.ids.is_empty() {
            return None;
        }
        let range = if self.paged {
            let start = self.visible.start / PAGE_SIZE as usize * PAGE_SIZE as usize;
            start..(start + PAGE_SIZE as usize).min(self.ids.len())
        } else {
            prefetch(self.visible.start, self.ids.len())
        };
        (range.start != self.start || range.len() != self.rows.len()).then_some(range)
    }
}

impl LibraryView {
    pub(super) fn set_paged(&mut self, paged: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.results.paged != paged {
            self.classification.selection.clear();
        }
        self.results.paged = paged;
        self.page_input.update(cx, |input, cx| {
            input.set_value("", window, cx);
            input.set_placeholder(crate::label(jump_hint(paged)), window, cx);
        });
    }

    pub(super) fn reload_in_place(&mut self, cx: &mut Context<Self>) {
        // A second child-window event may supersede a refresh already in flight.
        let anchor = if self.results.ready {
            Anchor::capture(&self.results.ids, self.results.visible.start)
        } else {
            self.results.anchor
        };
        self.load(self.query.offset, cx);
        self.results.anchor = anchor;
    }

    pub(super) fn fetch_visible(&mut self, cx: &mut Context<Self>) {
        if self.search_error.is_some() {
            return;
        }
        let Some(range) = self.results.request() else {
            return;
        };
        let request = Command::Rows {
            generation: self.query.generation,
            start: range.start,
            ids: self.results.ids[range].to_vec(),
            trash: self.in_trash(),
        };
        if let Err(error) = self.send(request) {
            self.search_error = Some(error);
            self.results.ready = false;
            cx.notify();
        } else {
            self.results.pending = true;
        }
    }

    pub(super) fn reveal(
        &mut self,
        index: usize,
        strategy: ScrollStrategy,
        cx: &mut Context<Self>,
    ) {
        let page = index / PAGE_SIZE as usize * PAGE_SIZE as usize;
        self.query.offset = page as u32;
        let local = if self.results.paged {
            index - page
        } else {
            index
        };
        if strategy == ScrollStrategy::Top {
            self.list_scroll.scroll_to_item_strict(local, strategy);
        } else {
            self.list_scroll.scroll_to_item(local, strategy);
        }
        self.results
            .jump(index, strategy, &mut self.classification.selection);
        self.fetch_visible(cx);
        cx.notify();
    }

    pub(super) fn select_row(
        &mut self,
        index: usize,
        extend: bool,
        toggle: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(&id) = self.results.ids.get(index) else {
            return;
        };
        if self.editor.saving {
            return;
        }
        self.list_focus.focus(window, cx);
        self.results.notice = None;
        self.results
            .picks
            .pick(&self.results.ids, index, extend, toggle);
        self.selected = if self.results.picks.contains(id) {
            Some(id)
        } else {
            self.results.picks.ids.last().copied()
        };
        self.reveal(index, ScrollStrategy::Nearest, cx);
        self.show_selection(window, cx);
    }

    pub(super) fn copy_keys(&mut self, formatted: bool, cx: &mut Context<Self>) {
        if self.in_trash() || !self.results.ready || self.results.picks.ids.is_empty() {
            return;
        }
        if formatted && self.copy_into_project(self.results.picks.ids.clone(), cx) {
            return;
        }
        let request = style_clipboard::KeyCopy {
            generation: self.query.generation,
            ids: self.results.picks.ids.clone(),
            format: self.prefs.library.copy_format.clone(),
            formatted,
            ticket: style_clipboard::copies(cx).start(),
        };
        self.results.notice = if self.send(Command::Keys(request)).is_ok() {
            None
        } else {
            Some("action-failed")
        };
        cx.notify();
    }

    pub(super) fn write_keys(
        &mut self,
        keys: Vec<String>,
        request: style_clipboard::KeyCopy,
        cx: &mut App,
    ) {
        if let Some(value) = crate::naming::copy_text(&request.format, &keys, request.formatted) {
            style_clipboard::plain(value, cx);
            self.results.notice = Some("keys-copied");
        }
    }

    pub(super) fn table_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let key = &event.keystroke;
        if self.search.read(cx).is_composing()
            || self.page_input.read(cx).is_composing()
            || self.editor.composing(cx)
            || self
                .classification
                .form
                .as_ref()
                .is_some_and(|form| form.input.read(cx).is_composing())
        {
            return false;
        }
        if matches!(key.key.as_str(), "p" | "o")
            && key.modifiers.control
            && key.modifiers.shift
            && !key.modifiers.alt
            && !key.modifiers.platform
            && !event.is_held
        {
            self.start_project(key.key == "o", window, cx);
            return true;
        }
        if key.key == "0" && key.modifiers == gpui::Modifiers::control() && !event.is_held {
            self.sort_by(reference_application::SearchSort::Registration, cx);
            return true;
        }
        if key.key == "f"
            && key.modifiers.control
            && key.modifiers.shift
            && !key.modifiers.alt
            && !key.modifiers.platform
        {
            self.open_search(window, cx);
            return true;
        }
        if key.key == "f" && key.modifiers == gpui::Modifiers::control() {
            if Self::narrow(window) {
                self.show_editor = false;
            }
            self.search.update(cx, |field, cx| {
                field.focus(window, cx);
                field.select_all(window, cx);
            });
            cx.notify();
            return true;
        }
        if key.key == "escape"
            && !event.is_held
            && !event.prefer_character_input
            && !key.modifiers.modified()
            && self.inspector.edit_visible(
                !self.inspector_visible(window),
                Self::narrow(window),
                self.show_editor,
            )
            && !self.editor.saving
            && !self.search.read(cx).focus_handle(cx).is_focused(window)
            && !self.page_input.read(cx).focus_handle(cx).is_focused(window)
            && self.classification.form.is_none()
        {
            self.cancel_edit(window, cx);
            return true;
        }
        if !self.results.ready || self.results.ids.is_empty() {
            return false;
        }
        if (self.search.read(cx).focus_handle(cx).is_focused(window)
            || self.page_input.read(cx).focus_handle(cx).is_focused(window))
            && key.key == "down"
            && !key.modifiers.modified()
        {
            self.select_row(self.results.visible.start, false, false, window, cx);
            return true;
        }
        if !self.list_focus.is_focused(window) {
            return false;
        }
        if matches!(key.key.as_str(), "left" | "right") && !key.modifiers.modified() {
            let dx = if key.key == "left" { 48. } else { -48. };
            self.results
                .horizontal
                .scroll(gpui::px(dx), gpui::px(0.), false);
            cx.notify();
            return true;
        }
        if key.key == "p" && !key.modifiers.modified() && !event.is_held && !self.in_trash() {
            self.open_files(cx);
            return true;
        }
        let current = self
            .selected
            .and_then(|id| self.results.rank(id))
            .unwrap_or(self.results.visible.start);
        if key.key == "c" && key.modifiers.control {
            self.copy_keys(key.modifiers.shift, cx);
            return true;
        }
        if key.key == "space" && !event.is_held {
            if let Some(id) = self.results.space_target(current) {
                let selection = &mut self.classification.selection;
                selection.set(id, !selection.checked.contains(&id));
                cx.notify();
            }
            return true;
        }
        if let Some(index) = move_to(
            &key.key,
            current,
            self.results.ids.len(),
            self.results.visible.len().saturating_sub(1).max(1),
        ) {
            self.select_row(index, key.modifiers.shift, false, window, cx);
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cache_is_bounded_during_random_scrolling_and_adjacent_pages_overlap() {
        for pos in [0, 49, 50, 61_700, 99_999] {
            let window = prefetch(pos, 100_000);
            assert!(window.contains(&pos));
            assert!(window.len() <= 150);
            assert!(window.end <= 100_000);
        }
        assert!(prefetch(49, 100_000).contains(&51));
        assert!(prefetch(50, 100_000).contains(&49));
        assert_eq!(prefetch(0, 0), 0..0);
    }
    #[test]
    fn rapid_jumps_keep_one_request_in_flight_and_discard_old_positions() {
        let mut state = Table {
            ids: (1..=100_000).map(ReferenceId).collect(),
            ready: true,
            visible: 0..14,
            ..Table::default()
        };
        assert_eq!(state.request(), Some(0..100));
        state.pending = true;
        state.visible = 50_000..50_014;
        assert_eq!(state.request(), None);
        state.visible = 99_985..100_000;
        assert_eq!(state.request(), None);
        state.pending = false;
        assert!(!state.wanted(0, 100));
        assert!(state.wanted(99_900, 100));
        state.paged = true;
        assert_eq!(state.request(), Some(99_950..100_000));
    }

    #[test]
    fn moving_over_page_boundaries_never_wraps_or_loses_the_target() {
        assert_eq!(move_to("down", 49, 100_000, 17), Some(50));
        assert_eq!(move_to("pageup", 50, 100_000, 17), Some(33));
        assert_eq!(move_to("pagedown", 99_999, 100_000, 17), Some(99_999));
        assert_eq!(move_to("end", 0, 100_000, 17), Some(99_999));
        assert_eq!(move_to("home", 99_999, 100_000, 17), Some(0));
        assert_eq!(move_to("up", 0, 0, 17), None);
    }
    #[test]
    fn reducing_a_large_selection_releases_order_and_membership_capacity() {
        let ids: Vec<_> = (1..=100_000).map(ReferenceId).collect();
        for by_filter in [true, false] {
            let mut picks = Picks::default();
            picks.pick(&ids, 0, false, false);
            picks.pick(&ids, 99_999, true, false);
            assert_eq!(picks.ids.len(), 100_000);
            if by_filter {
                picks.retain(&ids[..1]);
            } else {
                picks.pick(&ids, 0, false, false);
            }
            assert_eq!(picks.ids, [ids[0]]);
            assert!(picks.contains(ids[0]));
            assert!(!picks.contains(ids[1]));
            assert!(picks.ids.capacity() <= 256);
            assert!(picks.members.capacity() <= 256);
        }
    }

    #[test]
    fn filtering_preserves_a_visible_toggled_anchor_and_drops_a_hidden_one() {
        let ids = [ReferenceId(3), ReferenceId(1), ReferenceId(2)];
        let mut picks = Picks::default();
        picks.pick(&ids, 0, false, false);
        picks.pick(&ids, 1, false, true);
        picks.pick(&ids, 1, false, true);
        picks.retain(&ids);
        assert_eq!(picks.ids, [ids[0]]);
        picks.pick(&ids, 2, true, false);
        assert_eq!(picks.ids, [ids[1], ids[2]]);
        picks.retain(&ids[2..]);
        assert_eq!(picks.anchor, None);
        picks.retain(&ids[..2]);
        assert!(picks.ids.is_empty());
        assert!(!picks.contains(ids[2]));
    }

    #[test]
    fn citations_keep_individual_and_reverse_range_selection_order() {
        let ids = [ReferenceId(3), ReferenceId(1), ReferenceId(2)];
        let mut selection = Picks::default();
        selection.pick(&ids, 2, false, false);
        selection.pick(&ids, 0, false, true);
        assert_eq!(selection.ids, [ids[2], ids[0]]);
        selection.pick(&ids, 1, true, false);
        assert_eq!(selection.ids, [ids[0], ids[1]]);
        selection.pick(&ids, 2, false, false);
        selection.pick(&ids, 0, true, false);
        assert_eq!(selection.ids, [ids[2], ids[1], ids[0]]);
        selection.retain(&[ids[0], ids[2]]);
        assert_eq!(selection.ids, [ids[2], ids[0]]);
        assert_eq!(citation(&["b".into(), "a".into()]), "[@b; @a]");
    }
}
