//! Label navigation and bulk classification.
mod menu;
use self::menu::Entry;
use crate::ui::theme::rgb;
use gpui::{Context, Div, FontWeight, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::Input,
        menu::ContextMenuExt as _,
        v_flex,
    },
};
use reference_domain::{Label, LabelKind};

use super::{ACCENT, ERROR, INK, LINE, PAPER, TINT, caption};
use crate::ui::{LibraryView, label, layout::Side, worker::Scope};

fn action(name: &'static str, icon: IconName) -> Button {
    Button::new(name)
        .small()
        .ghost()
        .icon(icon)
        .tooltip(label(name))
        .accessibility_label(label(name))
}

impl LibraryView {
    fn label_row(&self, item: &Label, cx: &Context<Self>) -> impl IntoElement + use<> {
        let id = item.id;
        let active = self.query.scope == Scope::Label(id);
        let panel = &self.classification;
        let selection = &panel.selection;
        let disabled = panel.busy() || panel.form.is_some() || self.unavailable;
        let icon = match item.kind {
            LabelKind::Collection => IconName::Folder,
            LabelKind::Tag => IconName::Tag,
        };
        h_flex()
            .id(("label", id.0 as u64))
            .w_full()
            .h(px(36.))
            .px_1()
            .rounded_md()
            .gap_1()
            .when(active, |row| row.bg(rgb(TINT)).text_color(rgb(ACCENT)))
            .child(
                h_flex()
                    .id("browse")
                    .h_full()
                    .pl_1()
                    .gap_2()
                    .min_w_0()
                    .flex_1()
                    .cursor_pointer()
                    .hover(|style| style.text_color(rgb(ACCENT)))
                    .child(icon)
                    .child(div().truncate().flex_1().min_w_0().child(item.name.clone()))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.switch_scope(Scope::Label(id), cx)),
                    ),
            )
            .map(|row| {
                if self.query.in_trash() {
                    row
                } else if selection.checked.is_empty() {
                    let original = item.clone();
                    row.child(
                        action("rename", IconName::Pencil)
                            .disabled(disabled)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_label_form(
                                    original.kind,
                                    Some(original.clone()),
                                    window,
                                    cx,
                                );
                            })),
                    )
                } else {
                    row.children(
                        [
                            ("add-links", IconName::Plus, true),
                            ("remove-links", IconName::Minus, false),
                        ]
                        .map(|(name, icon, assigned)| {
                            let possible = selection.can_change(id, assigned);
                            action(name, icon)
                                .disabled(disabled || self.results.current().is_none() || !possible)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.change_links(id, assigned, cx)
                                }))
                        }),
                    )
                }
            })
            .context_menu(Entry::Scope(Scope::Label(id)).popup(cx))
            .occlude(true)
    }

    fn label_section(&self, kind: LabelKind, cx: &Context<Self>) -> Div {
        let panel = &self.classification;
        let (title, new, empty, group) = match kind {
            LabelKind::Collection => (
                "collections",
                "add-collection",
                "no-collections",
                panel.collections,
            ),
            LabelKind::Tag => ("tags", "add-tag", "no-tags", panel.tags),
        };
        let mut entries = panel
            .labels
            .iter()
            .filter(|item| item.kind == kind)
            .peekable();
        let active = !group.is_open()
            && entries
                .clone()
                .any(|item| self.query.scope == Scope::Label(item.id));
        let section = v_flex().gap_1().flex_none().child(
            h_flex()
                .id(("label-section", kind as usize))
                .justify_between()
                .px_1()
                .child(
                    group
                        .header(title, label(title))
                        .flex_1()
                        .when(active, |b| b.bg(rgb(TINT)).text_color(rgb(ACCENT)))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.classification.group_mut(kind).toggle();
                            cx.notify();
                        })),
                )
                .when(!self.query.in_trash(), |header| {
                    header.child(
                        action(new, IconName::Plus)
                            .disabled(panel.busy() || panel.form.is_some() || self.unavailable)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_label_form(kind, None, window, cx)
                            })),
                    )
                })
                .context_menu(Entry::Section(kind).popup(cx))
                .occlude(true),
        );
        if !group.is_open() {
            return section;
        }
        if entries.peek().is_none() {
            return section.child(caption(empty).pl_2().py_2());
        }
        section.children(entries.map(|item| self.label_row(item, cx)))
    }

    fn label_controls(&self, cx: &Context<Self>) -> Div {
        let panel = &self.classification;
        let count = panel.selection.checked.len();
        let controls =
            v_flex()
                .gap_2()
                .flex_1()
                .min_w_0()
                .when_some(panel.feedback, |bar, feedback| {
                    let (message, color) = match feedback {
                        Ok(key) => (key, ACCENT),
                        Err(key) => (key, ERROR),
                    };
                    bar.child(caption(message).text_color(rgb(color)))
                });
        if let Some(form) = &panel.form {
            let title = match (panel.renaming(), form.kind) {
                (true, _) => "rename",
                (_, LabelKind::Collection) => "add-collection",
                (_, LabelKind::Tag) => "add-tag",
            };
            controls
                .child(
                    caption(title)
                        .text_color(rgb(INK))
                        .font_weight(FontWeight::SEMIBOLD),
                )
                .child(
                    Input::new(&form.input)
                        .aria_label(label(title))
                        .disabled(panel.busy()),
                )
                .child(
                    h_flex()
                        .gap_1()
                        .child(
                            Button::new("save-label")
                                .small()
                                .primary()
                                .flex_1()
                                .label(label(if panel.renaming() { "rename" } else { "create" }))
                                .disabled(panel.busy() || self.unavailable)
                                .on_click(cx.listener(|this, _, _, cx| this.save_label(cx))),
                        )
                        .child(
                            Button::new("cancel-label")
                                .small()
                                .ghost()
                                .label(label("cancel"))
                                .disabled(panel.busy())
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.request_leave(
                                        crate::ui::unsaved::Leave::Label,
                                        window,
                                        cx,
                                    );
                                })),
                        ),
                )
        } else if count > 0 {
            controls
                .child(
                    h_flex()
                        .justify_between()
                        .child(
                            div()
                                .text_color(rgb(ACCENT))
                                .child(format!("{count} {}", label("selected"))),
                        )
                        .child(
                            Button::new("uncheck")
                                .small()
                                .ghost()
                                .label(label("uncheck"))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.classification.selection.clear();
                                    this.classification.feedback = None;
                                    cx.notify();
                                })),
                        ),
                )
                .when(!self.query.in_trash(), |bar| {
                    bar.child(caption(if self.editing_checked() {
                        "finish-edit"
                    } else {
                        "change-links"
                    }))
                    .child(
                        Button::new("move-trash")
                            .outline()
                            .icon(IconName::Trash)
                            .label(label("move-trash"))
                            .disabled(
                                self.editing_checked()
                                    || panel.busy()
                                    || self.editor.saving
                                    || self.results.current().is_none()
                                    || self.unavailable,
                            )
                            .on_click(cx.listener(|this, _, _, cx| this.move_checked(cx))),
                    )
                })
        } else {
            controls.child(caption(if self.query.in_trash() {
                "restore-hint"
            } else {
                "pick-works"
            }))
        }
    }

    fn navigation(
        &self,
        scope: Scope,
        name: &'static str,
        icon: IconName,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        h_flex()
            .id(name)
            .h(px(38.))
            .flex_shrink_0()
            .px_2()
            .gap_2()
            .rounded_md()
            .cursor_pointer()
            .hover(|row| row.text_color(rgb(ACCENT)))
            .font_weight(FontWeight::SEMIBOLD)
            .when(self.query.scope == scope, |row| {
                row.bg(rgb(TINT)).text_color(rgb(ACCENT))
            })
            .child(icon)
            .child(label(name))
            .on_click(cx.listener(move |this, _, _, cx| this.switch_scope(scope, cx)))
            .context_menu(Entry::Scope(scope).popup(cx))
            .occlude(true)
    }

    fn sidebar_rail(&self, window: &gpui::Window, cx: &Context<Self>) -> Div {
        let labels = self.classification.labels.iter();
        v_flex()
            .h_full()
            .w(px(f32::from(crate::ui::layout::RAIL)))
            .flex_none()
            .items_center()
            .bg(rgb(PAPER))
            .border_r_1()
            .border_color(rgb(LINE))
            .pt_3()
            .pb_2()
            .gap_2()
            .children(
                [
                    (Scope::All, "all-works", IconName::Library),
                    (Scope::Trash, "trash", IconName::Trash),
                ]
                .map(|(scope, name, icon)| {
                    action(name, icon)
                        .when(self.query.scope == scope, |button| {
                            button.bg(rgb(TINT)).text_color(rgb(ACCENT))
                        })
                        .on_click(cx.listener(move |this, _, _, cx| this.switch_scope(scope, cx)))
                        .context_menu(Entry::Scope(scope).popup(cx))
                        .occlude(true)
                }),
            )
            .child(
                action("saved-views", IconName::BookMarked)
                    .disabled(self.unavailable)
                    .on_click(cx.listener(|this, _, window, cx| this.open_saved_views(window, cx)))
                    .context_menu(Entry::Views.popup(cx))
                    .occlude(true),
            )
            .child(div().h(px(1.)).w(px(24.)).bg(rgb(LINE)))
            .child(
                v_flex()
                    .id("sidebar-rail")
                    .w_full()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .overflow_y_scroll()
                    .gap_1()
                    .children(labels.map(|item| {
                        let scope = Scope::Label(item.id);
                        let (kind, icon) = match item.kind {
                            LabelKind::Collection => ("collections", IconName::Folder),
                            LabelKind::Tag => ("tags", IconName::Tag),
                        };
                        let text = format!("{}  {}", label(kind), item.name);
                        Button::new(("rail-label", item.id.0 as u64))
                            .small()
                            .ghost()
                            .icon(icon)
                            .tooltip(text.clone())
                            .accessibility_label(text)
                            .when(self.query.scope == scope, |button| {
                                button.bg(rgb(TINT)).text_color(rgb(ACCENT))
                            })
                            .on_click(
                                cx.listener(move |this, _, _, cx| this.switch_scope(scope, cx)),
                            )
                            .context_menu(Entry::Scope(scope).popup(cx))
                            .occlude(true)
                    })),
            )
            .child(
                action("research", IconName::BookOpen)
                    .disabled(self.unavailable)
                    .on_click(cx.listener(|this, _, _, cx| this.open_research(cx))),
            )
            .child(self.pane_toggle(Side::Left, window, cx))
    }

    pub(super) fn sidebar(&self, window: &gpui::Window, cx: &Context<Self>) -> Div {
        if !self.sidebar_visible(window) {
            return self.sidebar_rail(window, cx);
        }
        v_flex()
            .h_full()
            .w(px(f32::from(
                self.pane_width(crate::ui::layout::Side::Left, window),
            )))
            .overflow_hidden()
            .flex_shrink_0()
            .bg(rgb(PAPER))
            .border_r_1()
            .border_color(rgb(LINE))
            .text_size(px(14.))
            .child(
                v_flex()
                    .id("sidebar")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px_3()
                    .py_5()
                    .gap_5()
                    .child(
                        v_flex()
                            .flex_shrink_0()
                            .gap_1()
                            .child(self.navigation(Scope::All, "all-works", IconName::Library, cx))
                            .child(self.navigation(Scope::Trash, "trash", IconName::Trash, cx))
                            .child(
                                Button::new("saved-views")
                                    .ghost()
                                    .w_full()
                                    .px_2()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .icon(IconName::BookMarked)
                                    .label(label("saved-views"))
                                    .child(div().flex_1())
                                    .disabled(self.unavailable)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.open_saved_views(window, cx)
                                    }))
                                    .context_menu(Entry::Views.popup(cx))
                                    .occlude(true),
                            ),
                    )
                    .child(self.label_section(LabelKind::Collection, cx))
                    .child(self.label_section(LabelKind::Tag, cx))
                    .child(
                        Button::new("research")
                            .ghost()
                            .icon(IconName::BookOpen)
                            .label(label("research"))
                            .disabled(self.unavailable)
                            .on_click(cx.listener(|this, _, _, cx| this.open_research(cx))),
                    )
                    .child(self.project_sidebar(cx))
                    .child(
                        Button::new("sidebar-lists")
                            .ghost()
                            .icon(IconName::BookMarked)
                            .label(crate::ui::styles::text::label("paper-open"))
                            .disabled(self.unavailable)
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_citation_lists(window, cx)
                            })),
                    ),
            )
            .child(
                h_flex()
                    .flex_none()
                    .items_end()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .p_2()
                    .gap_1()
                    .child(self.pane_toggle(Side::Left, window, cx))
                    .child(self.label_controls(cx)),
            )
    }
}
