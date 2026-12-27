//! Word-facing search results and public bibliographic preview.
use super::*;
use crate::{
    theme::rgb,
    view::{ACCENT, ERROR, TINT},
};
use gpui::{Div, FontWeight, div, uniform_list};
use gpui_kit::component::{
    Disableable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    scroll::Scrollbar,
    v_flex,
};
use std::ops::Range;

fn caption(text: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(0x566976))
        .child(text.into())
}

impl Picker {
    fn row(&self, i: usize, cx: &Context<Self>) -> Option<Button> {
        let work = self.session.matches.works.get(i)?;
        let title = &work.bibliography.title;
        let active = self.session.selected == i;
        let generation = self.session.generation;
        Some(
            Button::new(("word-result", i))
                .ghost()
                .w_full()
                .h(px(56.))
                .disabled(self.session.status.is_some())
                .accessibility_label(title.clone())
                .aria_selected(active)
                .tooltip(title.clone())
                .when(active, |row| row.bg(rgb(TINT)))
                .child(
                    v_flex()
                        .w_full()
                        .min_w_0()
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(title.clone()),
                        )
                        .child(caption(summary(work)).truncate()),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.session.generation == generation && this.session.status.is_none() {
                        this.session.selected = i;
                        this.input.update(cx, |input, cx| input.focus(window, cx));
                        cx.notify();
                    }
                })),
        )
    }

    fn preview(&self) -> Div {
        let status = self.session.status;
        let mut preview = v_flex()
            .p_2()
            .gap_1()
            .rounded_md()
            .bg(rgb(0xf5f8fa))
            .h(px(85.))
            .flex_shrink_0()
            .justify_center();
        if let Some(work) = self.session.current() {
            let data = &work.bibliography;
            let mut details = vec![summary(work)];
            if let Some(doi) = &data.doi {
                details.push(format!("DOI {doi}"));
            }
            if let Some(pmid) = &data.pmid {
                details.push(format!("PMID {pmid}"));
            }
            preview = preview
                .child(caption(label("preview")).text_color(rgb(ACCENT)))
                .child(div().truncate().child(data.title.clone()))
                .child(caption(details.join("  /  ")).truncate());
        } else if let Some(key) = status {
            preview = preview.child(
                caption(label(key))
                    .when(!matches!(key, "searching" | "checking" | "empty"), |line| {
                        line.text_color(rgb(ERROR))
                    }),
            );
        }
        preview
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let matches = &self.session.matches;
        let selected = self.session.current().is_some() && !self.input.read(cx).is_composing();
        let count = if matches.total > MAX_RESULTS {
            format!(
                "{}{} / {MAX_RESULTS}{}",
                matches.total,
                label("results"),
                label("shown")
            )
        } else {
            format!("{}{}", matches.total, label("results"))
        };
        let results = uniform_list(
            "word-results",
            matches.works.len(),
            cx.processor(|this, range: Range<usize>, _, cx| {
                range.filter_map(|i| this.row(i, cx)).collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0()
        .w_full();
        v_flex()
            .size_full()
            .p_4()
            .gap_2()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x1c303f))
            .text_size(px(14.))
            .capture_key_down(cx.listener(Self::key))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(
                        gpui::img(crate::brand_image())
                            .size(px(26.))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label(if self.correction {
                                "correct-title"
                            } else {
                                "title"
                            })),
                    )
                    .child(
                        caption(format!(
                            "{}  {}",
                            label("library"),
                            library_name(&self.database)
                        ))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_right(),
                    ),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(caption(self.document.clone()).min_w_0().truncate())
                    .child(
                        caption(format!("{} {}", label("position"), self.position)).flex_shrink_0(),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.input)
                                .cleanable(true)
                                .aria_label(label("hint")),
                        ),
                    )
                    .child(caption(count)),
            )
            .child(
                v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child(results)
                    .child(Scrollbar::vertical(&self.scroll).viewport_from_layout()),
            )
            .child(self.preview())
            .child(
                h_flex()
                    .gap_2()
                    .w_full()
                    .child(
                        caption(label(if self.correction {
                            "correct-keys"
                        } else {
                            "keys"
                        }))
                        .flex_1()
                        .truncate(),
                    )
                    .child(
                        Button::new("word-cancel")
                            .outline()
                            .label(label("cancel"))
                            .on_click(cx.listener(|this, _, _, cx| this.close(None, cx))),
                    )
                    .child(
                        Button::new("word-insert")
                            .primary()
                            .label(label(if self.correction {
                                "correct-insert"
                            } else {
                                "insert"
                            }))
                            .disabled(!selected)
                            .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                    ),
            )
    }
}
