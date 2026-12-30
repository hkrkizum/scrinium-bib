//! Browse the bundled notices offline, keeping only the active text in a reader.

use super::{Notice, notices};
use crate::ui::{label, style_clipboard, theme::rgb};
use gpui::{
    App, Context, Entity, FontWeight, ScrollStrategy, UniformListScrollHandle, Window, div,
    prelude::*, px, uniform_list,
};
use gpui_kit::component::{
    Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    scroll::Scrollbar,
    v_flex,
};
use std::ops::Range;

/// Open the offline license browser from the library menu.
pub(crate) fn open(window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let panel = cx.new(|cx| Browser::new(window, cx));
    window.open_dialog(cx, move |dialog, window, _| {
        dialog
            .title(label("licenses"))
            .centered()
            .w((window.viewport_size().width - px(48.)).min(px(1040.)))
            .on_ok(|_, _, _| false)
            .child(panel.clone())
    });
}

struct Browser {
    filter: Entity<InputState>,
    catalog: Vec<Notice>,
    rows: Vec<usize>,
    scroll: UniformListScrollHandle,
    selected: Option<usize>,
    body: Entity<TextareaState>,
    copied: bool,
}

impl Browser {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(label("license-filter")));
        cx.subscribe_in(
            &filter,
            window,
            |this, field, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) && !field.read(cx).is_composing() {
                    let query = field.read(cx).value().trim().to_ascii_lowercase();
                    this.rows = this
                        .catalog
                        .iter()
                        .enumerate()
                        .filter_map(|(i, item)| {
                            item.title
                                .to_ascii_lowercase()
                                .contains(&query)
                                .then_some(i)
                        })
                        .collect();
                    if !this.rows.is_empty() {
                        this.scroll.scroll_to_item(0, ScrollStrategy::Top);
                    }
                    this.select(this.rows.first().copied(), window, cx);
                }
            },
        )
        .detach();
        let catalog = notices().unwrap_or_else(|_| {
            vec![Notice {
                title: label("licenses").to_owned(),
                text: label("license-failure").to_owned(),
            }]
        });
        Self {
            filter,
            rows: (0..catalog.len()).collect(),
            scroll: UniformListScrollHandle::new(),
            selected: Some(0),
            body: Self::reader(catalog.first(), window, cx),
            catalog,
            copied: false,
        }
    }

    fn reader(item: Option<&Notice>, window: &mut Window, cx: &mut App) -> Entity<TextareaState> {
        let text = item.map_or_else(String::new, |item| item.text.clone());
        cx.new(|cx| TextareaState::new(window, cx).default_value(text))
    }

    fn select(&mut self, item: Option<usize>, window: &mut Window, cx: &mut Context<Self>) {
        // Narrowing a filter often keeps the same reader. Preserve its scroll position.
        if self.selected != item {
            self.selected = item;
            self.copied = false;
            self.body = Self::reader(item.and_then(|i| self.catalog.get(i)), window, cx);
        }
        cx.notify();
    }

    fn row(&self, index: usize, cx: &Context<Self>) -> Option<Button> {
        let item = *self.rows.get(index)?;
        let title = self.catalog.get(item)?.title.clone();
        let active = self.selected == Some(item);
        Some(
            Button::new(("license", index))
                .w_full()
                .accessibility_label(title.clone())
                .tooltip(title.clone())
                .child(div().w_full().text_size(px(14.)).truncate().child(title))
                .aria_selected(active)
                .map(|b| if active { b.primary() } else { b.ghost() })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.select(Some(item), window, cx)),
                ),
        )
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let current = self.selected.and_then(|i| self.catalog.get(i));
        let sidebar = (window.viewport_size().width * 0.28).min(px(254.));
        let header = h_flex()
            .w_full()
            .gap_3()
            .child(
                div().w(sidebar).flex_none().child(
                    Input::new(&self.filter)
                        .cleanable(true)
                        .aria_label(label("license-filter")),
                ),
            )
            .when_some(current, |row, item| {
                row.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(item.title.clone()),
                )
                .child(
                    Button::new("license-copy")
                        .small()
                        .outline()
                        .label(label(if self.copied {
                            "license-copied"
                        } else {
                            "license-copy"
                        }))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(row) = this.selected.and_then(|i| this.catalog.get(i)) {
                                style_clipboard::plain(row.text.clone(), cx);
                            }
                            this.copied = true;
                            cx.notify();
                        })),
                )
            });
        let list = v_flex()
            .relative()
            .w(sidebar)
            .flex_none()
            .border_1()
            .border_color(rgb(0xdce3e8))
            .rounded_md()
            .overflow_hidden()
            .child(
                uniform_list(
                    "license-list",
                    self.rows.len(),
                    cx.processor(|this, range: Range<usize>, _, cx| {
                        range.filter_map(|i| this.row(i, cx)).collect::<Vec<_>>()
                    }),
                )
                .track_scroll(&self.scroll)
                .flex_1()
                .min_h_0()
                .w_full(),
            )
            .child(Scrollbar::vertical(&self.scroll).viewport_from_layout());
        let content = h_flex()
            .w_full()
            .flex_1()
            .min_h_0()
            .items_stretch()
            .gap_3()
            .when(current.is_some(), |content| {
                content.child(list).child(
                    div().flex_1().min_w_0().child(
                        Textarea::new(&self.body)
                            .text_size(px(14.))
                            .readonly(true)
                            .h_full()
                            .aria_label(label("license-text")),
                    ),
                )
            })
            .when(current.is_none(), |content| {
                content.child(label("license-empty"))
            });
        let footer = h_flex()
            .w_full()
            .gap_3()
            .text_size(px(13.))
            .text_color(rgb(0x566976))
            .child(div().w(sidebar).flex_none().child(format!(
                "{} / {} {}",
                self.rows.len(),
                self.catalog.len(),
                label("count")
            )))
            .child(div().flex_1().child(label("license-info")))
            .child(
                Button::new("license-close")
                    .small()
                    .outline()
                    .label(label("license-close"))
                    .on_click(|_, window, cx| window.close_dialog(cx)),
            );
        v_flex()
            .w_full()
            .h((window.viewport_size().height - px(176.)).clamp(px(250.), px(558.)))
            .text_size(px(14.))
            .text_color(rgb(0x1c303f))
            .gap_3()
            .child(header)
            .child(content)
            .child(footer)
    }
}
