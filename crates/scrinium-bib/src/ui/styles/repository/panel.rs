//! Virtualized search results; visible controls never own a network request.
use crate::ui::theme::rgb;
use gpui::{Div, div, uniform_list};
use gpui_kit::component::{
    Disableable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::Input,
    v_flex,
};
use std::ops::Range;

use super::*;
use crate::ui::theme::ACCENT;

const MUTED: u32 = 0x566976;
const LINE: u32 = 0xdce3e8;

fn button(key: &'static str) -> Button {
    Button::new(key)
        .small()
        .outline()
        .label(label(key))
        .accessibility_label(label(key))
}

fn caption(value: impl Into<gpui::SharedString>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(rgb(MUTED))
        .child(value.into())
}

impl Browser {
    fn filters(&self, cx: &Context<Self>) -> Div {
        let filters = [
            ("all", Scope::All),
            ("installed", Scope::Installed),
            ("updates", Scope::Updates),
            ("selected", Scope::Selected),
        ];
        h_flex()
            .gap_2()
            .w_full()
            .children(filters.map(|(key, scope)| {
                button(key)
                    .aria_selected(scope == self.scope)
                    .when(scope == self.scope, |button| button.primary())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.scope = scope;
                        this.filter(cx);
                    }))
            }))
            .child(div().flex_1())
            .when_some(self.list.remote.as_ref(), |row, repo| {
                row.child(caption(format!(
                    "{} {} {}",
                    label("cached"),
                    repo.entries().len(),
                    label("count")
                )))
            })
            .child(caption(format!(
                "{} {} {}",
                label("results"),
                self.rows.len(),
                label("count")
            )))
    }

    fn row(&self, index: usize, cx: &Context<Self>) -> Option<Div> {
        let id = self.rows.get(index)?;
        let installed = self.list.installed(id);
        let remote = self.list.remote.as_ref().and_then(|repo| repo.get(id));
        let kind = self.list.kind(id);
        let checked = self.list.picks.contains(id);
        let state = label(match kind {
            Kind::Builtin => "builtin",
            Kind::Local => "local",
            Kind::Installed => "installed",
            Kind::Update => "updates",
            Kind::Available => "available",
        });
        let (title, format, dependent) = if let Some(entry) = remote {
            (&entry.title, entry.format.as_str(), entry.dependent)
        } else {
            let info = installed?;
            (
                &info.title,
                info.format.as_deref().unwrap_or_default(),
                info.parent.is_some(),
            )
        };
        let mut details = format.to_owned();
        if dependent {
            details.push_str(&format!("   {}", label("dependent")));
        }
        if let Some(entry) = remote {
            details.push_str(&format!("   {} {} UTC", label("published"), entry.updated));
        }
        details.push_str(&format!("   {id}"));
        Some(
            h_flex()
                .w_full()
                .h(px(56.))
                .gap_2()
                .px_2()
                .border_b_1()
                .border_color(rgb(LINE))
                .when(checked, |row| row.bg(rgb(crate::ui::theme::TINT)))
                .child(
                    div()
                        .w(px(24.))
                        .flex_none()
                        .when(kind.selectable(), |slot| {
                            let id = id.clone();
                            slot.child(
                                Checkbox::new(("repo-check", index))
                                    .accessibility_label(title.clone())
                                    .tooltip(title.clone())
                                    .checked(checked)
                                    .disabled(self.busy)
                                    .on_change(cx.listener(move |this, value: &bool, _, cx| {
                                        if !this.busy
                                            && this.list.picks.contains(&id) != *value
                                            && this.list.toggle(&id)
                                        {
                                            if this.scope == Scope::Selected {
                                                this.filter(cx);
                                            }
                                            cx.notify();
                                        }
                                    })),
                            )
                        }),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(title.clone()))
                        .child(caption(details).truncate()),
                )
                .child(
                    caption(state)
                        .flex_none()
                        .when(kind == Kind::Update, |item| item.text_color(rgb(ACCENT))),
                )
                .when_some(installed, |row, info| {
                    let id = id.clone();
                    row.child(
                        Button::new(("repo-show", index))
                            .small()
                            .outline()
                            .label(label("use"))
                            .tooltip(info.title.clone())
                            .disabled(self.busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                if !this.busy {
                                    this.apply_to_owner(window, cx, |manager| {
                                        manager.selected = id.clone()
                                    });
                                }
                            })),
                    )
                }),
        )
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let count = self.list.picks.len();
        h_flex()
            .gap_2()
            .w_full()
            .child(format!("{} {count} {}", label("selected"), label("count")))
            .child(
                button("clear")
                    .disabled(self.busy || count == 0)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if !this.busy {
                            this.list.picks.clear();
                            if this.scope == Scope::Selected {
                                this.filter(cx);
                            }
                            cx.notify();
                        }
                    })),
            )
            .child(div().flex_1())
            .child(
                button("review")
                    .primary()
                    .disabled(self.busy || !(1..=128).contains(&count))
                    .on_click(cx.listener(|this, _, window, cx| this.stage(window, cx))),
            )
            .child(button("close").on_click(cx.listener(|this, _, window, cx| {
                this.closed.set(true);
                window.close_dialog(cx);
            })))
    }
}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let limit = self.list.picks.len() > 128;
        let message = if limit {
            label("limit").to_owned()
        } else {
            self.message.clone()
        };
        v_flex()
            .w_full()
            .h((window.viewport_size().height - px(176.)).clamp(px(290.), px(585.)))
            .gap_2()
            .text_size(px(14.))
            .text_color(rgb(0x1c303f))
            .child(
                v_flex()
                    .child(caption(label("privacy")))
                    .child(caption(label("dependencies"))),
            )
            .child(
                h_flex()
                    .gap_2()
                    .w_full()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.query)
                                .small()
                                .cleanable(true)
                                .aria_label(label("search")),
                        ),
                    )
                    .child(
                        button("refresh")
                            .disabled(self.busy)
                            .on_click(cx.listener(|this, _, _, cx| this.load(true, cx))),
                    ),
            )
            .child(self.filters(cx))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .border_1()
                    .border_color(rgb(LINE))
                    .rounded_md()
                    .overflow_hidden()
                    .when(self.rows.is_empty(), |list| {
                        list.child(caption(label("empty")).p_3())
                    })
                    .child(
                        uniform_list(
                            "repository-list",
                            self.rows.len(),
                            cx.processor(|this, range: Range<usize>, _, cx| {
                                range
                                    .filter_map(|index| this.row(index, cx))
                                    .collect::<Vec<_>>()
                            }),
                        )
                        .track_scroll(&self.scroll)
                        .flex_1()
                        .min_h_0()
                        .w_full(),
                    ),
            )
            .child(
                caption(message).when(limit || self.failed, |line| line.text_color(rgb(0x935319))),
            )
            .child(self.footer(cx))
    }
}
