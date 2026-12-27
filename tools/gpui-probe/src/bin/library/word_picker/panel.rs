//! Word-facing search results and public bibliographic preview.
use super::*;
use crate::{
    theme::rgb,
    view::{ACCENT, ERROR, TINT},
};
use gpui::{Div, FontWeight, div, uniform_list};
use gpui_kit::assets::IconName;
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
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

impl Picker {
    fn candidates(&self, cx: &Context<Self>) -> Div {
        let matches = &self.session.matches;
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
        let duplicate = self
            .session
            .current()
            .is_some_and(|work| self.order.items.iter().any(|row| row.id == work.id));
        let full = self.order.items.len() >= order::LIMIT;
        let add = if duplicate {
            "added"
        } else if full {
            "full"
        } else {
            "add"
        };
        v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.input)
                                .cleanable(true)
                                .disabled(self.session.status == Some("checking"))
                                .aria_label(label("hint")),
                        ),
                    )
                    .child(caption(count).flex_shrink_0()),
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
            .when(self.destination.mode != Mode::Correct, |column| {
                column.child(
                    Button::new("word-add")
                        .w_full()
                        .outline()
                        .label(label(add))
                        .disabled(
                            duplicate
                                || full
                                || self.session.current().is_none()
                                || self.composing(cx),
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                )
            })
    }

    fn ordered_item(&self, i: usize, cx: &Context<Self>) -> Option<Div> {
        let item = self.order.items.get(i)?;
        let active = self.order.active == i;
        let last = i + 1 == self.order.items.len();
        let title = &item.bibliography.title;
        let actions = [
            ("move-up", IconName::ChevronUp, Adjustment::Up, i == 0),
            ("move-down", IconName::ChevronDown, Adjustment::Down, last),
            ("remove", IconName::X, Adjustment::Remove, false),
        ];
        Some(
            h_flex()
                .w_full()
                .gap_1()
                .h(px(51.))
                .px_1()
                .rounded_md()
                .when(active, |row| row.bg(rgb(TINT)))
                .child(
                    caption((i + 1).to_string())
                        .w(px(18.))
                        .text_color(rgb(ACCENT)),
                )
                .child(
                    Button::new(("cite-choice", i))
                        .ghost()
                        .flex_1()
                        .min_w_0()
                        .h(px(48.))
                        .aria_selected(active)
                        .accessibility_label(title.clone())
                        .tooltip(title.clone())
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
                                .child(caption(summary(item)).truncate()),
                        )
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.order.active = i;
                            cx.notify();
                        })),
                )
                .children(actions.map(|(key, icon, action, edge)| {
                    Button::new((key, i))
                        .small()
                        .ghost()
                        .icon(icon)
                        .disabled(
                            edge || self.session.status == Some("checking") || self.composing(cx),
                        )
                        .tooltip(label(key))
                        .accessibility_label(format!("{} {}", title, label(key)))
                        .on_click(cx.listener(move |this, _, _, cx| this.adjust(i, action, cx)))
                })),
        )
    }

    fn ordered(&self, cx: &Context<Self>) -> Div {
        let count = self.order.items.len();
        let empty = self.order.selection(self.session.current()).is_empty();
        let rows = uniform_list(
            "citation-entries",
            count,
            cx.processor(|this, range: Range<usize>, _, cx| {
                range
                    .filter_map(|i| this.ordered_item(i, cx))
                    .collect::<Vec<_>>()
            }),
        )
        .track_scroll(&self.order_scroll)
        .flex_1()
        .min_h_0()
        .w_full();
        let checking = self.session.status == Some("checking");
        let invalid = self.options(cx).validate().is_err();
        v_flex()
            .h_full()
            .w(px(360.))
            .flex_shrink_0()
            .gap_2()
            .border_l_1()
            .border_color(rgb(0xdce3e8))
            .pl_3()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label("order")),
                    )
                    .child(caption(format!("{count} / {}", order::LIMIT))),
            )
            .child(
                v_flex()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .when(count == 0, |panel| {
                        panel
                            .child(caption(label(if empty { "list-empty" } else { "quick" })).p_2())
                    })
                    .when(count != 0, |panel| {
                        panel
                            .child(rows)
                            .child(Scrollbar::vertical(&self.order_scroll).viewport_from_layout())
                    }),
            )
            .child(
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(rgb(0xdce3e8))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(label("modifiers")),
            )
            .child(
                h_flex().gap_2().w_full().children(
                    ["page", "prefix", "suffix"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, key)| {
                            v_flex()
                                .gap_1()
                                .min_w_0()
                                .flex_1()
                                .child(caption(label(key)))
                                .child(
                                    Input::new(&self.fields[i])
                                        .small()
                                        .disabled(checking)
                                        .aria_label(label(key)),
                                )
                        }),
                ),
            )
            .child(
                h_flex().gap_2().child(caption(label("suppress"))).children(
                    ["author", "year", "work-title"]
                        .into_iter()
                        .enumerate()
                        .map(|(i, key)| {
                            Checkbox::new(key)
                                .label(label(key))
                                .checked(self.suppress[i])
                                .disabled(checking)
                                .on_change(cx.listener(move |this, value: &bool, _, cx| {
                                    this.suppress[i] = *value;
                                    cx.notify();
                                }))
                        }),
                ),
            )
            .child(
                caption(label(if invalid { "invalid" } else { "restrictions" }))
                    .when(invalid, |text| text.text_color(rgb(ERROR))),
            )
    }
}

impl Render for Picker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let destination = &self.destination;
        let correction = destination.mode == Mode::Correct;
        let (title, accept) = match destination.mode {
            Mode::Correct => ("correct-title", "correct-insert"),
            Mode::Edit => ("edit-title", "edit-insert"),
            _ => ("title", "insert"),
        };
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
                            .child(label(title)),
                    )
                    .child(
                        caption(format!(
                            "{}  {}",
                            label("library"),
                            library_name(&destination.database)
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
                    .child(caption(destination.document.clone()).min_w_0().truncate())
                    .child(
                        caption(format!("{} {}", label("position"), destination.position))
                            .flex_shrink_0(),
                    ),
            )
            .child(
                h_flex()
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .gap_3()
                    .child(self.candidates(cx))
                    .when(!correction, |body| body.child(self.ordered(cx))),
            )
            .child(
                h_flex()
                    .gap_2()
                    .w_full()
                    .child(
                        caption(label(if correction { "correct-keys" } else { "keys" }))
                            .flex_1()
                            .min_w_0()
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
                            .label(label(accept))
                            .disabled(!self.ready(cx))
                            .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                    ),
            )
    }
}
