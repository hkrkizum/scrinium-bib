//! The dialog never changes the style selection until an explicit preview.
use super::*;
use crate::ui::theme::ACCENT;
use crate::ui::theme::rgb;
use gpui::{Div, div, uniform_list};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Textarea,
    v_flex,
};
use std::ops::Range;

fn caption(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(0x566976))
        .child(text.into())
}

impl Panel {
    fn result(&self, index: usize, cx: &Context<Self>) -> Option<Div> {
        let row = self.rows.get(index)?;
        let id = row.id.clone();
        Some(
            h_flex()
                .h(px(56.))
                .w_full()
                .gap_2()
                .border_b_1()
                .border_color(rgb(0xdce3e8))
                .child(
                    div()
                        .w(px(52.))
                        .text_color(rgb(ACCENT))
                        .child(format!("{}%", row.percent)),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(row.title.clone()))
                        .child(caption(row.preview.clone()).truncate()),
                )
                .child(
                    Button::new(("example-select", index))
                        .small()
                        .outline()
                        .label(label("select"))
                        .accessibility_label(format!("{} {}", label("select"), row.title))
                        .tooltip(row.title.clone())
                        .disabled(self.busy)
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.select(&id, window, cx)),
                        ),
                ),
        )
    }

    fn status(&self, long: bool) -> Div {
        if let Some(key) = self.error.or(long.then_some("long")) {
            return caption(label(key)).text_color(rgb(crate::ui::theme::ERROR));
        }
        if self.busy {
            return caption(label("busy"));
        }
        let mut text = format!(
            "{} {} / {}",
            label("checked"),
            self.checked,
            self.catalog.styles().len()
        );
        if self.rows.len() < self.checked {
            text.push_str(&format!(
                "   {} {}",
                label("skipped"),
                self.checked - self.rows.len()
            ));
        }
        caption(text)
    }
}

impl Render for Panel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let input = self.input.read(cx);
        let example = input.value();
        let long = example.chars().take(4097).count() > 4096;
        let ready = !self.busy && !input.is_composing() && !long && !example.trim().is_empty();
        let source = label(if self.sample { "sample" } else { "work" });
        let action = if self.checked > 0 && self.checked < self.catalog.styles().len() {
            "more"
        } else {
            "rank"
        };
        let results = uniform_list(
            ("example-results", self.checked),
            self.rows.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.filter_map(|i| this.result(i, cx)).collect::<Vec<_>>()
            }),
        )
        .w_full()
        .h((window.viewport_size().height - px(400.)).clamp(px(112.), px(224.)));
        v_flex()
            .w_full()
            .gap_2()
            .text_size(px(14.))
            .text_color(rgb(0x1c303f))
            .child(caption(label("local")))
            .child(
                div()
                    .truncate()
                    .child(format!("{source}   {}", self.work.bibliography.title)),
            )
            .child(
                Textarea::new(&self.input)
                    .aria_label(label("hint"))
                    .h(px(74.))
                    .readonly(self.busy),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        Button::new("example-rank")
                            .small()
                            .primary()
                            .label(label(action))
                            .disabled(!ready || self.checked >= self.catalog.styles().len())
                            .on_click(cx.listener(|this, _, _, cx| this.compare(cx))),
                    )
                    .child(self.status(long)),
            )
            .when(self.checked == 0, |body| {
                body.child(caption(label("overview")))
            })
            .child(results)
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(caption(label("note")).flex_1())
                    .child(
                        Button::new("example-close")
                            .small()
                            .outline()
                            .label(label("close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}
