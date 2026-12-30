use super::{Panel, label};
use crate::ui::theme::rgb;
use gpui::{Context, Div, div, prelude::*, px, uniform_list};
use gpui_kit::{
    assets::IconName,
    base::SelectableText,
    component::{
        Disableable as _, Selectable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        v_flex,
    },
};

impl Panel {
    pub(in super::super) fn find_button(&self, cx: &Context<Self>) -> Button {
        Button::new("word-find")
            .small()
            .ghost()
            .icon(IconName::Search)
            .selected(self.find.open)
            .tooltip(label("open"))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.find.open {
                    this.close_find(window, cx);
                } else {
                    this.open_find(window, cx);
                }
            }))
    }

    pub(in super::super) fn find_bar(&self, cx: &Context<Self>) -> Div {
        let count = self.find.unused.len();
        let position = if self.find.pending.is_some() {
            "...".to_owned()
        } else if let Some(hits) = &self.find.results {
            let (i, n, more) = hits.position();
            format!("{i}/{n}{}", if more { "+" } else { "" })
        } else {
            String::new()
        };
        let nav = |id: &'static str, icon, previous| {
            Button::new(id)
                .small()
                .ghost()
                .icon(icon)
                .tooltip(label(id))
                .disabled(
                    self.find.pending.is_some()
                        || self.find.input.read(cx).value().trim().is_empty(),
                )
                .on_click(
                    cx.listener(move |this, _, window, cx| this.visit_match(previous, window, cx)),
                )
        };
        v_flex()
            .w_full()
            .gap_1()
            .flex_none()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(rgb(0xdce3e8))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        div().min_w_0().flex_1().child(
                            Input::new(&self.find.input)
                                .small()
                                .cleanable(true)
                                .aria_label(label("query")),
                        ),
                    )
                    .child(div().flex_none().text_size(px(12.)).child(position))
                    .child(nav("previous", IconName::ChevronUp, true))
                    .child(nav("next", IconName::ChevronDown, false))
                    .child(
                        Button::new("word-find-close")
                            .small()
                            .ghost()
                            .icon(IconName::X)
                            .tooltip(label("close"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.close_find(window, cx)),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .gap_1()
                    .flex_wrap()
                    .child(
                        Button::new("word-change")
                            .small()
                            .compact()
                            .ghost()
                            .label(label("last"))
                            .tooltip(label("last-help"))
                            .disabled(self.find.changed.is_none())
                            .on_click(cx.listener(|this, _, window, cx| {
                                if let Some(paragraph) = this.find.changed {
                                    this.clear_find_hits(cx);
                                    this.go_to(paragraph, window, cx);
                                }
                            })),
                    )
                    .child(
                        Button::new("word-follow")
                            .small()
                            .compact()
                            .ghost()
                            .label(label("follow"))
                            .tooltip(label("follow-help"))
                            .selected(self.find.follow)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.find.follow = !this.find.follow;
                                cx.notify();
                            })),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("word-unused")
                            .small()
                            .compact()
                            .ghost()
                            .label(format!("{} {count}", label("unused")))
                            .tooltip(label("unused-help"))
                            .disabled(count == 0)
                            .selected(self.find.show_unused)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.find.show_unused = !this.find.show_unused;
                                cx.notify();
                            })),
                    ),
            )
            .when(self.find.show_unused && count > 0, |bar| {
                bar.child(
                    uniform_list(
                        "word-unused-keys",
                        count,
                        cx.processor(|panel, range: std::ops::Range<usize>, _, _| {
                            range
                                .filter_map(|idx| {
                                    let key = panel.find.unused.get(idx)?;
                                    Some(div().w_full().h(px(24.)).truncate().px_2().child(
                                        SelectableText::new(
                                            ("word-unused-key", idx),
                                            format!("@{key}"),
                                        ),
                                    ))
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .h(px(count.min(4) as f32 * 24.))
                    .w_full(),
                )
            })
    }
}
