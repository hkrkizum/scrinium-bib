//! Side-by-side copies of the current and proposed citation text.
use super::*;
use crate::{
    theme::rgb,
    view::{ACCENT, ERROR},
};
use gpui::{Div, FontWeight, div};
use gpui_kit::assets::IconName;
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
    fn toolbar(&self, small: bool, cx: &Context<Self>) -> Div {
        let settings = self.tray == Tray::Settings;
        let export = self.tray == Tray::Export;
        h_flex()
            .w_full()
            .flex_shrink_0()
            .h(px(40.))
            .px_2()
            .gap_1()
            .border_b_1()
            .border_color(rgb(0xdce3e8))
            .child(self.tabs(small, cx))
            .when(self.live.is_some(), |row| row.child(self.find_button(cx)))
            .child(
                Button::new("toggle-settings")
                    .small()
                    .icon(IconName::Settings)
                    .when(!small, |button| button.label(label("preview-settings")))
                    .tooltip(label("toggle-settings"))
                    .aria_selected(settings)
                    .map(|b| if settings { b.primary() } else { b.ghost() })
                    .on_click(
                        cx.listener(|this, _, window, cx| this.toggle(Tray::Settings, window, cx)),
                    ),
            )
            .child(
                Button::new("toggle-export")
                    .small()
                    .label(label(if small {
                        "short-export"
                    } else {
                        "preview-export"
                    }))
                    .icon(if export {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    })
                    .tooltip(label("toggle-export"))
                    .aria_selected(export)
                    .map(|b| if export { b.primary() } else { b.outline() })
                    .disabled(self.comparison.is_none())
                    .on_click(
                        cx.listener(|this, _, window, cx| this.toggle(Tray::Export, window, cx)),
                    ),
            )
    }

    fn footer(&self, small: bool, cx: &Context<Self>) -> Div {
        let page = self.showing_pages();
        let raw = self
            .comparison
            .as_ref()
            .is_some_and(|c| c.preview.unformatted());
        let status = if self.session.mode == Mode::Hold {
            "hold"
        } else if !self.session.current {
            "stale-preview"
        } else if page && self.pages.loading() {
            "busy-preview"
        } else if raw {
            "raw-page"
        } else if self.session.mode == Mode::Manual {
            "manual"
        } else {
            "auto"
        };
        h_flex()
            .h(px(36.))
            .flex_shrink_0()
            .w_full()
            .px_2()
            .gap_1()
            .border_t_1()
            .border_color(rgb(0xdce3e8))
            .text_size(px(12.))
            .when(page, |row| row.child(self.navigation(cx)))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .px_1()
                    .text_color(rgb(if raw || self.failed { ERROR } else { 0x526577 }))
                    .child(label(status))
                    .when(!small, |text| {
                        text.when_some(self.comparison.as_ref(), |text, c| {
                            let (sites, works) = c.preview.counts;
                            text.child(format!(
                                "     {} {sites}    {} {works}",
                                label("fields"),
                                label("works")
                            ))
                        })
                    }),
            )
            .when(self.zoomable(), |row| row.child(self.magnification(cx)))
    }

    fn policy_bar(&self, cx: &Context<Self>) -> Div {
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
            .flex_wrap()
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
                    }),
            )
    }

    fn comparison(&self, small: bool, cx: &Context<Self>) -> Div {
        let container = v_flex().size_full().min_h_0();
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
        container.child(self.live_view(comparison, small, cx))
    }

    pub(super) fn pair(&self, comparison: &Comparison, small: bool) -> Div {
        v_flex()
            .size_full()
            .p_2()
            .gap_2()
            .child(
                (if small { v_flex() } else { h_flex() })
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_stretch()
                    .gap_3()
                    .child(reader("before", &comparison.original).min_h_0())
                    .child(reader("after", &comparison.formatted).min_h_0()),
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
                h_flex().gap_2().flex_wrap().children(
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
                                .small()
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.showing_pages() {
            self.resolve_destination(window, cx);
            self.pages.tick(window, cx);
        }
        let small = window.viewport_size().width < px(640.);
        let raw = self
            .comparison
            .as_ref()
            .is_some_and(|c| c.preview.unformatted());
        let updating = self.notice == label("reading");
        let stale = self.comparison.is_some() && !self.session.current;
        let message = if stale && !updating {
            Some(format!("{}  {}", label("previous"), self.notice))
        } else if self.pages.loading() && self.tray == Tray::Export {
            Some(label("page-loading").to_owned())
        } else if self.comparison.is_none()
            || self.tray != Tray::Closed
            || (self.failed && !raw)
            || (!self.failed && !updating && self.notice != label("ready"))
        {
            Some(self.notice.clone())
        } else if raw && self.showing_pages() {
            Some(label("raw-note").to_owned())
        } else {
            None
        };
        v_flex()
            .size_full()
            .bg(rgb(0xffffff))
            .text_color(rgb(0x1c303f))
            .text_size(px(14.))
            .child(self.toolbar(small, cx))
            .when(self.tray == Tray::Settings, |body| {
                body.child(
                    v_flex()
                        .flex_none()
                        .p_2()
                        .gap_2()
                        .child(self.policy_bar(cx))
                        .child(self.inputs(cx)),
                )
            })
            .when(self.tray == Tray::Export, |body| {
                body.child(self.outputs(cx).p_2())
            })
            .when(self.find.open && self.live.is_some(), |row| {
                row.child(self.find_bar(cx))
            })
            .when_some(message, |body, text| {
                body.child(
                    div()
                        .id("word-feedback")
                        .w_full()
                        .max_h(px(54.))
                        .overflow_y_scroll()
                        .text_color(rgb(if self.failed && !raw { ERROR } else { ACCENT }))
                        .px_3()
                        .py_1()
                        .text_size(px(13.))
                        .child(gpui_kit::base::SelectableText::new("word-notice", text)),
                )
            })
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .child(self.comparison(small, cx))
                    .when(self.zoomable(), |frame| frame.child(self.zoom_wheel(cx))),
            )
            .when(self.comparison.is_some(), |body| {
                body.child(self.footer(small, cx))
            })
    }
}
