//! Native, read-only manuscript text. Only visible paragraphs and a small
//! scroll margin need rich text layout or a selection state.

mod layout;

use self::layout::{Edit, markup, picked};
use super::super::word_documents::reading::{Body, Paragraph, Span};
use crate::{
    theme::rgb,
    view::{ACCENT, ERROR, TINT},
};
use gpui::{
    Context, EventEmitter, ListAlignment, ListOffset, ListState, Task, Window, div, list,
    prelude::*, px,
};
use gpui_kit::base::{Scrollbar, TextView, TextViewStyle, Theme};
use std::{ops::Range, sync::Arc, time::Duration};

/// A citation's zero-based site index in the current draft.
pub(super) struct Picked(pub usize);

/// The scroll position belongs to the reader, not to a particular snapshot.
pub(super) struct Reader {
    body: Arc<Body>,
    list: ListState,
    highlight: Range<usize>,
    clear: Option<Task<()>>,
}

impl EventEmitter<Picked> for Reader {}

impl Reader {
    /// Start at the first paragraph without highlighting the initial load.
    pub(super) fn new(body: Arc<Body>, _: &mut Window, _: &mut Context<Self>) -> Self {
        Self {
            list: ListState::new(body.paragraphs.len(), ListAlignment::Top, px(240.)),
            body,
            highlight: 0..0,
            clear: None,
        }
    }

    /// Keep the logical top paragraph and its pixel offset across saves.
    pub(super) fn replace(&mut self, body: Arc<Body>, _: &mut Window, cx: &mut Context<Self>) {
        let edit = Edit::between(&self.body.paragraphs, &body.paragraphs);
        if edit.old.is_empty() && edit.new.is_empty() {
            return;
        }
        let first = self.body.paragraphs.is_empty();
        let mut top = self.list.logical_scroll_top();
        self.list.splice(edit.old.clone(), edit.new.len());
        if !first {
            top.item_ix = edit.anchor(top.item_ix);
            self.list.scroll_to(top);
        }
        self.body = body;
        self.flash(if first { 0..0 } else { edit.new }, cx);
    }

    /// Reveal the start of a paragraph, including one taller than the viewport.
    pub(super) fn jump(&mut self, paragraph: usize, _: &mut Window, cx: &mut Context<Self>) {
        if paragraph < self.body.paragraphs.len() {
            self.list.scroll_to(ListOffset {
                item_ix: paragraph,
                offset_in_item: px(0.),
            });
            self.flash(paragraph..paragraph + 1, cx);
        }
    }

    fn flash(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.highlight = range;
        // Dropping the previous task cancels its timer on another jump or save.
        self.clear = (!self.highlight.is_empty()).then(|| {
            cx.spawn(async |view, cx| {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                // The reader may have closed while the timer was running.
                let _ = view.update(cx, |reader, cx| {
                    reader.highlight = 0..0;
                    cx.notify();
                });
            })
        });
        cx.notify();
    }
}

impl Render for Reader {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = self.body.clone();
        let highlight = self.highlight.clone();
        let reader = cx.weak_entity();
        let style = TextViewStyle::from_theme(&Theme::global(cx))
            .with_foreground(rgb(0x243846).into())
            .with_link(rgb(ACCENT).into());
        let error_bg = u32::from(rgb(0xfff4ef)) >> 8;
        let paragraphs = list(self.list.clone(), move |index, _, _| {
            let Some(paragraph) = body.paragraphs.get(index) else {
                return div().into_any_element();
            };
            let error = paragraph.spans.iter().any(|s| s.error);
            let active = highlight.contains(&index);
            let reader = reader.clone();
            let snapshot = Arc::downgrade(&body);
            let text = TextView::html(("docx-paragraph", index), markup(paragraph, error_bg))
                .selectable(true)
                .style(style.clone())
                .on_link_click(move |url, _, _, cx| {
                    if let (Some(site), Some(reader), Some(body)) =
                        (picked(url), reader.upgrade(), snapshot.upgrade())
                    {
                        reader.update(cx, |reader, cx| {
                            if Arc::ptr_eq(&reader.body, &body) {
                                cx.emit(Picked(site));
                            }
                        });
                    }
                });
            div()
                .w_full()
                .min_h(px(26.))
                .py_1()
                .px_4()
                .border_l_2()
                .border_color(rgb(if error {
                    ERROR
                } else if active {
                    ACCENT
                } else {
                    0xffffff
                }))
                .when(active, |row| row.bg(rgb(TINT)))
                .child(text)
                .into_any_element()
        });
        div()
            .relative()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .bg(rgb(0xffffff))
            .text_size(px(16.))
            .line_height(px(25.))
            .child(paragraphs.size_full())
            .child(Scrollbar::vertical(&self.list).viewport_from_layout())
    }
}
