//! Side-by-side copies of the current and proposed citation text.
use super::*;
use crate::{
    theme::rgb,
    view::{ACCENT, ERROR},
};
use gpui::{Div, FontWeight, div};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{Input, Textarea},
    select::Select,
    v_flex,
};

fn note(text: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(13.))
        .text_color(rgb(0x566976))
        .child(text.into())
}

fn reader(name: &'static str, field: &Entity<TextareaState>) -> Div {
    v_flex()
        .gap_1()
        .flex_1()
        .min_w_0()
        .h_full()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(label(name)))
        .child(
            div().flex_1().min_h_0().child(
                Textarea::new(field)
                    .readonly(true)
                    .text_size(px(14.))
                    .h_full()
                    .aria_label(label(name)),
            ),
        )
}

impl Panel {
    fn header(&self, cx: &Context<Self>) -> Div {
        let held = self.session.mode == Mode::Hold;
        let modes = [
            ("auto", Mode::Auto),
            ("hold", Mode::Hold),
            ("manual", Mode::Manual),
        ];
        h_flex()
            .gap_2()
            .w_full()
            .flex_shrink_0()
            .child(gpui::img(crate::brand_image()).size(px(25.)))
            .child(
                div()
                    .text_size(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .flex_1()
                    .child(label("heading")),
            )
            .children(modes.map(|(key, mode)| {
                let active = self.session.mode == mode;
                let name = if held && active { "resume" } else { key };
                Button::new(key)
                    .small()
                    .label(label(name))
                    .aria_selected(active)
                    .map(|button| {
                        if active {
                            button.primary()
                        } else {
                            button.outline()
                        }
                    })
                    .disabled(self.locked || (held && !active))
                    .on_click(cx.listener(move |this, _, window, cx| this.policy(mode, window, cx)))
            }))
            .child(
                Button::new("refresh")
                    .small()
                    .outline()
                    .label(label("refresh"))
                    .disabled(self.blocked() || self.catalog.is_none())
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.commit_path(Trigger::Refresh, window, cx)
                    })),
            )
    }

    fn inputs(&self, cx: &Context<Self>) -> Div {
        let hint = match self.session.mode {
            Mode::Auto => "auto-info",
            Mode::Manual => "manual-info",
            Mode::Hold => "hold-info",
        };
        v_flex()
            .gap_2()
            .w_full()
            .flex_shrink_0()
            .child(note(label(hint)))
            .when_some(
                self.target
                    .as_ref()
                    .filter(|t| Some(&t.path) == self.source.as_ref()),
                |body, t| {
                    body.child(
                        note(format!("{}  {}", label("draft-project"), t.name))
                            .text_color(rgb(ACCENT)),
                    )
                },
            )
            .child(
                h_flex()
                    .gap_2()
                    .w_full()
                    .child(note(label("source")).w(px(85.)))
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.path)
                                .aria_label(label("input"))
                                .disabled(self.blocked())
                                .cleanable(true),
                        ),
                    )
                    .child(
                        Button::new("open")
                            .outline()
                            .label(label("open"))
                            .disabled(self.blocked())
                            .on_click(cx.listener(|this, _, window, cx| this.browse(window, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .w_full()
                    .child(note(label("style")).w(px(85.)))
                    .when_some(self.catalog.as_ref(), |row, catalog| {
                        row.child(
                            div().flex_1().min_w_0().child(
                                Select::new(catalog)
                                    .accessibility_label(label("style"))
                                    .menu_max_h(px(260.))
                                    .highlight_matches(true)
                                    .disabled(self.blocked()),
                            ),
                        )
                    })
                    .when(self.catalog.is_none(), |row| {
                        row.child(
                            Button::new("styles")
                                .small()
                                .outline()
                                .label(label("retry"))
                                .disabled(self.blocked())
                                .on_click(
                                    cx.listener(|this, _, window, cx| {
                                        this.load_catalog(window, cx)
                                    }),
                                ),
                        )
                    })
                    .when_some(self.comparison.as_ref(), |row, c| {
                        let (fields, works) = c.preview.counts;
                        row.child(note(format!(
                            "{} {fields}   {} {works}",
                            label("fields"),
                            label("works")
                        )))
                    }),
            )
    }

    fn comparison(&self, cx: &Context<Self>) -> Div {
        let container = v_flex().gap_2().flex_1().min_h_0().w_full();
        let Some(comparison) = &self.comparison else {
            return container
                .items_center()
                .justify_center()
                .rounded_md()
                .border_1()
                .border_color(rgb(0xdce3e8))
                .bg(rgb(0xf5f8fa))
                .child(note(label("empty")));
        };
        container.child(self.live_view(comparison, cx))
    }

    pub(super) fn pair(&self, comparison: &Comparison) -> Div {
        v_flex()
            .size_full()
            .gap_2()
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_stretch()
                    .gap_3()
                    .child(reader("before", &comparison.original))
                    .child(reader("after", &comparison.formatted)),
            )
            .when(!comparison.preview.report.is_empty(), |body| {
                body.child(
                    div()
                        .id("docx-report")
                        .w_full()
                        .max_h(px(82.))
                        .overflow_y_scroll()
                        .rounded_md()
                        .p_2()
                        .bg(rgb(0xf5f8fa))
                        .text_size(px(13.))
                        .child(gpui_kit::base::SelectableText::new(
                            "inspection",
                            comparison.preview.report.clone(),
                        )),
                )
            })
    }

    fn outputs(&self, cx: &Context<Self>) -> Div {
        let draft = self
            .target
            .as_ref()
            .is_some_and(|t| Some(&t.path) == self.source.as_ref());
        let buttons = [
            (Output::Csl, "csl", "csl-tip"),
            (
                Output::Submission,
                "submission",
                if draft {
                    "draft-submit"
                } else {
                    "submission-tip"
                },
            ),
            (
                Output::WordStandard,
                "word-standard",
                if draft {
                    "draft-standard"
                } else {
                    "word-standard-tip"
                },
            ),
            (Output::BibTex, "bibtex", "bibtex-tip"),
            (Output::Pdf, "pdf", "pdf-tip"),
        ];
        v_flex()
            .w_full()
            .gap_2()
            .flex_shrink_0()
            .border_t_1()
            .border_color(rgb(0xdce3e8))
            .pt_2()
            .child(note(label(if draft { "draft-copies" } else { "copies" })))
            .child(
                h_flex().gap_2().children(
                    buttons
                        .into_iter()
                        .filter(|(kind, _, _)| {
                            if draft {
                                *kind != Output::BibTex
                            } else {
                                *kind != Output::Pdf
                            }
                        })
                        .map(|(kind, key, help)| {
                            Button::new(key)
                                .label(label(key))
                                .tooltip(label(help))
                                .map(|button| {
                                    if kind == Output::Csl {
                                        button.primary()
                                    } else {
                                        button.outline()
                                    }
                                })
                                .disabled(!self.allowed(kind))
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.save(kind, window, cx)
                                }))
                        }),
                ),
            )
    }
}

impl Render for Panel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .size_full()
            .p_4()
            .gap_3()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x1c303f))
            .text_size(px(14.))
            .child(self.header(cx))
            .child(self.inputs(cx))
            .child(
                div()
                    .id("word-feedback")
                    .w_full()
                    .max_h(px(68.))
                    .overflow_y_scroll()
                    .text_color(rgb(if self.failed { ERROR } else { ACCENT }))
                    .text_size(px(13.))
                    .child(gpui_kit::base::SelectableText::new(
                        "word-notice",
                        if self.comparison.is_some() && !self.session.current {
                            format!("{}  {}", label("previous"), self.notice)
                        } else {
                            self.notice.clone()
                        },
                    )),
            )
            .child(self.comparison(cx))
            .child(self.outputs(cx))
    }
}
