//! Native, read-only manuscript text. Only visible paragraphs and a small
//! scroll margin need rich text layout or a selection state.

mod layout;
mod paper;

use self::{
    layout::{Edit, marked, picked},
    paper::Paper,
};
use super::super::word_documents::reading::{Body, Paragraph, Span};
use crate::{
    theme::rgb,
    view::{ACCENT, ERROR, TINT},
};
use gpui::{
    Context, EventEmitter, ListAlignment, ListOffset, ListState, Task, Window, div, list,
    prelude::*, px, relative,
};
use gpui_kit::base::{Scrollbar, TextView, TextViewStyle, Theme};
use std::{ops::Range, sync::Arc, time::Duration};

/// A citation's zero-based site index in the current draft.
pub(super) struct Picked(pub usize);

/// The scroll position belongs to the reader, not to a particular snapshot.
pub(super) struct Reader {
    body: Arc<Body>,
    list: ListState,
    zoom: u16,
    highlight: Range<usize>,
    hit: Option<(usize, Range<usize>)>,
    clear: Option<Task<()>>,
}

impl EventEmitter<Picked> for Reader {}

impl Reader {
    /// Start at the first paragraph without highlighting the initial load.
    pub(super) fn new(body: Arc<Body>, _: &mut Window, _: &mut Context<Self>) -> Self {
        Self {
            list: ListState::new(body.paragraphs.len(), ListAlignment::Top, px(240.)),
            body,
            zoom: 100,
            highlight: 0..0,
            hit: None,
            clear: None,
        }
    }

    /// GPUI invalidates cached line wraps when the column changes width.
    /// A font change at the same width also needs proportional remeasurement.
    pub(super) fn set_zoom(&mut self, percent: u16, cx: &mut Context<Self>) {
        if self.zoom != percent {
            self.zoom = percent;
            self.list.remeasure();
            cx.notify();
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

    pub(super) fn set_hit(&mut self, hit: Option<(usize, Range<usize>)>, cx: &mut Context<Self>) {
        if self.hit != hit {
            self.hit = hit;
            cx.notify();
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
        let paper = Paper::at(self.zoom);
        let body = self.body.clone();
        let highlight = self.highlight.clone();
        let reader = cx.weak_entity();
        let style = TextViewStyle::from_theme(&Theme::global(cx))
            .with_foreground(rgb(0x19242f).into())
            .with_link(rgb(ACCENT).into());
        let hit = self.hit.clone();
        let found_bg = u32::from(rgb(0xffe99c)) >> 8;
        let error_bg = u32::from(rgb(0xfff4ef)) >> 8;
        let paragraphs = list(self.list.clone(), move |index, _, _| {
            let Some(paragraph) = body.paragraphs.get(index) else {
                return div().into_any_element();
            };
            let error = paragraph.spans.iter().any(|s| s.error);
            let active = highlight.contains(&index);
            let reader = reader.clone();
            let snapshot = Arc::downgrade(&body);
            let selected = hit
                .as_ref()
                .filter(|(n, _)| *n == index)
                .map(|(_, r)| (r.clone(), found_bg));
            let text = TextView::html(
                ("docx-paragraph", index),
                marked(paragraph, error_bg, selected),
            )
            .selectable(true)
            .style(style.clone())
            .text_size(px(paper.font))
            .line_height(px(paper.line))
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
                .min_h(px(paper.line + paper.after))
                .pb(px(paper.after))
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
            .flex()
            .justify_center()
            .size_full()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .p(px(8.))
            .bg(rgb(0xeaf0f3))
            .child(
                div()
                    .size_full()
                    .min_w_0()
                    .max_w(px(paper.width))
                    .shadow_md()
                    .bg(rgb(0xffffff))
                    .overflow_hidden()
                    .child(
                        paragraphs
                            .size_full()
                            .px(relative(0.11))
                            .py(px(paper.inset)),
                    ),
            )
            .child(Scrollbar::vertical(&self.list).viewport_from_layout())
    }
}
