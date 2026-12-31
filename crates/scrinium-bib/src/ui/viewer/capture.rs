//! Bridge from a read-only, verified PDF snapshot to the extraction form.
//! No write is performed here: the form asks for confirmation first.
use gpui::{App, Context, Div, Entity, EventEmitter, Window, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::Button,
    h_flex,
    menu::{ContextMenuExt as _, PopupMenuItem},
};
use std::ops::Range;
use std::sync::Arc;

use super::{Capture, Reader, Scale, Selection, Source, label, rgb};

/// Requests to populate or annotate a research field.
pub(crate) enum CaptureEvent {
    /// Propose a value derived from the selection.
    Value(Capture),
    /// Insert the original quote unchanged.
    Quote(Capture),
    /// Record a page with no quote, including image-only pages.
    Page(Capture),
}

impl EventEmitter<CaptureEvent> for Reader {}

/// Embed the same selectable viewer in a split pane, using the exact bytes
/// whose digest was verified by the caller, even if the external file changes.
pub(crate) fn reader(
    bytes: Arc<[u8]>,
    page: usize,
    range: Option<Range<usize>>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<Reader> {
    cx.new(|cx| {
        let mut reader = Reader::new(Source::Verified(bytes), window, cx);
        reader.go_to(page, range, window, cx);
        reader
    })
}

#[derive(Clone, Copy)]
enum Action {
    Value,
    Quote,
    Page,
}

const ACTIONS: [(Action, &str); 3] = [
    (Action::Value, "pdf-use-value"),
    (Action::Quote, "pdf-use-quote"),
    (Action::Page, "pdf-use-page"),
];

impl Action {
    fn enabled(self, capture: Option<&Capture>) -> bool {
        capture.is_some_and(|capture| matches!(self, Self::Page) || capture.range.is_some())
    }

    fn emit(self, capture: Capture, cx: &mut Context<Reader>) {
        cx.emit(match self {
            Self::Value => CaptureEvent::Value(capture),
            Self::Quote => CaptureEvent::Quote(capture),
            Self::Page => CaptureEvent::Page(Capture::page(capture.page - 1)),
        });
    }
}

impl Reader {
    /// Jump to a one-based page and make an indexed match immediately
    /// selectable. Keep the request while the worker opens the document.
    pub(crate) fn go_to(
        &mut self,
        page: usize,
        range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.cancel_search(cx);
        let Some(index) = page
            .checked_sub(1)
            .filter(|&i| self.count == 0 || i < self.count)
        else {
            self.selection = None;
            self.status = Some("pdf-range-lost");
            return;
        };
        self.scale = Scale::Page;
        if self.count == 0 {
            self.current = index;
        } else {
            self.jump(index, window, cx);
        }
        self.selection = range.and_then(|r| Selection::from_range(index, r));
        cx.notify();
    }

    /// Read the current selection, or the current physical page if there is none.
    pub(crate) fn capture(&self) -> Option<Capture> {
        let index = self
            .selection
            .and_then(Selection::completed_page)
            .unwrap_or(self.current);
        self.capture_at(index)
    }

    fn capture_at(&self, index: usize) -> Option<Capture> {
        if self.error.is_some() {
            return None;
        }
        let page = self.cache.get(&index)?;
        let hit = self.selection.or(self.search_hit);
        Some(
            hit.and_then(|s| s.capture(index, &page.layer))
                .unwrap_or_else(|| Capture::page(index)),
        )
    }

    pub(super) fn evidence_menu(
        &self,
        page: Div,
        index: usize,
        cx: &Context<Self>,
    ) -> gpui::AnyElement {
        if !self.source.embedded() {
            return page.into_any_element();
        }
        let owner = cx.weak_entity();
        page.id(("pdf-evidence", index))
            .context_menu(move |mut menu, _, cx| {
                let capture = owner
                    .upgrade()
                    .and_then(|reader| reader.read(cx).capture_at(index));
                for (action, key) in ACTIONS {
                    let owner = owner.clone();
                    let capture = capture.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label(key))
                            .disabled(!action.enabled(capture.as_ref()))
                            .on_click(move |_, _, cx| {
                                if let (Some(reader), Some(capture)) =
                                    (owner.upgrade(), capture.clone())
                                {
                                    reader.update(cx, |_, cx| action.emit(capture, cx));
                                }
                            }),
                    );
                }
                menu
            })
            .occlude(true)
            .into_any_element()
    }

    pub(super) fn evidence_bar(&self, cx: &Context<Self>) -> Div {
        let current = self.capture();
        h_flex()
            .flex_none()
            .px_2()
            .h(px(38.))
            .gap_2()
            .bg(rgb(0xf9fbfb))
            .children(ACTIONS.map(|(action, key)| {
                Button::new(key)
                    .small()
                    .outline()
                    .label(label(key))
                    .disabled(!action.enabled(current.as_ref()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if let Some(capture) = this.capture() {
                            action.emit(capture, cx);
                        }
                    }))
            }))
    }
}
