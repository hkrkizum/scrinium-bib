//! The inspector header stays visible while the selected work scrolls.

use gpui::{Context, Div, FontWeight, div, prelude::*, px, rgb};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
};

use super::{ACCENT, INK, LINE, MUTED, PAPER, TINT, caption, choice, heading};
use crate::{
    LibraryView,
    inspector::{Intent, Panel, Preview, Section, Value},
    label,
};

impl LibraryView {
    fn inspector_rail(&self, cx: &Context<Self>) -> Div {
        let (name, icon) = match &self.inspector.panel {
            Panel::Registration => ("register", IconName::Plus),
            Panel::Editing => ("editing", IconName::Pencil),
            _ => ("detail", IconName::BookOpen),
        };
        let action = |name: &'static str, icon| {
            Button::new(name)
                .small()
                .ghost()
                .icon(icon)
                .tooltip(label(name))
                .accessibility_label(label(name))
        };
        v_flex()
            .h_full()
            .w(px(f32::from(crate::layout::RAIL)))
            .flex_none()
            .items_center()
            .bg(rgb(PAPER))
            .border_l_1()
            .border_color(rgb(LINE))
            .py_3()
            .gap_2()
            .child(
                action(name, icon)
                    .bg(rgb(TINT))
                    .text_color(rgb(ACCENT))
                    .on_click(cx.listener(|this, _, _, cx| this.reveal_inspector(cx))),
            )
            .when(
                !matches!(self.inspector.panel, Panel::Registration | Panel::Editing),
                |rail| {
                    let busy = self.editor.saving || self.unavailable;
                    if self.editing.is_some() {
                        rail.child(
                            action("resume-edit", IconName::Pencil)
                                .disabled(busy)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.resume_edit(window, cx)),
                                ),
                        )
                    } else {
                        rail.when_some(self.selected, |rail, id| {
                            rail.child(
                                action("edit", IconName::Pencil)
                                    .disabled(busy || self.classification.busy())
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.begin_edit(id, window, cx)
                                    })),
                            )
                        })
                        .child(
                            action("new-work", IconName::Plus).disabled(busy).on_click(
                                cx.listener(|this, _, window, cx| {
                                    this.new_registration(window, cx)
                                }),
                            ),
                        )
                    }
                },
            )
    }

    pub(super) fn right_panel(&self, window: &gpui::Window, cx: &Context<Self>) -> Div {
        if !self.inspector_visible(window) {
            return self.inspector_rail(cx);
        }
        let panel = &self.inspector.panel;
        let mut column = v_flex()
            .w(px(f32::from(
                self.pane_width(crate::layout::Side::Right, window),
            )))
            .overflow_hidden()
            .h_full()
            .flex_shrink_0()
            .min_w_0()
            .bg(rgb(PAPER))
            .border_l_1()
            .border_color(rgb(LINE));
        if matches!(panel, Panel::Registration) && self.editing.is_none() {
            return column.child(self.editor(cx));
        }
        let editing = self.inspector.editing();
        let busy = self.editor.saving || self.unavailable;
        let header = h_flex().justify_between().child(heading("detail")).child(
            Button::new("new-work")
                .small()
                .outline()
                .icon(IconName::Plus)
                .label(label("new-work"))
                .disabled(busy || self.editing.is_some())
                .on_click(cx.listener(|this, _, window, cx| this.new_registration(window, cx))),
        );
        let bar = h_flex()
            .gap_1()
            .child(
                choice("preview", !editing)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| {
                        if this.inspector.editing()
                            && let Some(id) = this.edit_id()
                        {
                            this.request_detail(id, Intent::Preview);
                            cx.notify();
                        }
                    })),
            )
            .child(
                choice(
                    if !editing && self.editing.is_some() {
                        "resume-edit"
                    } else {
                        "edit"
                    },
                    editing,
                )
                .disabled(busy || (self.editing.is_none() && !matches!(panel, Panel::Preview(_))))
                .on_click(cx.listener(|this, _, window, cx| {
                    if this.inspector.editing() {
                        return;
                    }
                    if this.editing.is_some() {
                        this.resume_edit(window, cx);
                    } else if let Panel::Preview(preview) = &this.inspector.panel {
                        this.begin_edit(preview.id, window, cx);
                    }
                })),
            );
        let bar = if let Panel::Preview(saved) = panel
            && saved.rows.iter().any(|row| row.section != Section::Basic)
        {
            bar.child(div().flex_1()).child(
                Button::new("preview-toggle")
                    .small()
                    .ghost()
                    .label(label(if saved.collapsed.is_empty() {
                        "fold-all"
                    } else {
                        "unfold-all"
                    }))
                    .on_click(cx.listener(|this, _, _, cx| {
                        if let Panel::Preview(saved) = &mut this.inspector.panel {
                            saved.toggle_all();
                            cx.notify();
                        }
                    })),
            )
        } else {
            bar
        };
        column = column.child(
            v_flex()
                .flex_none()
                .px_4()
                .py_3()
                .gap_2()
                .border_b_1()
                .border_color(rgb(LINE))
                .child(header)
                .child(bar)
                .when(!editing && self.editing.is_some(), |d| {
                    let same = matches!((&self.editing, panel),
                        (Some(edit), Panel::Preview(preview)) if edit.original.id == preview.id);
                    d.child(caption(if same {
                        "preview-saved"
                    } else {
                        "editing-other"
                    }))
                }),
        );
        match panel {
            Panel::Editing => column.child(self.editor(cx)),
            Panel::Preview(preview) => column.child(self.preview(preview, cx)),
            Panel::Failed => column.child(caption("detail-failed").p_4()),
            _ => column.child(caption("detail-loading").p_4()),
        }
    }

    pub(super) fn attachment_widget(&self) -> Option<gpui::Entity<crate::files::AttachmentPanel>> {
        let target = self.attachment_target();
        self.attachments
            .as_ref()
            .filter(|(id, _)| Some(*id) == target)
            .map(|(_, panel)| panel.clone())
    }

    fn preview(&self, preview: &Preview, cx: &Context<Self>) -> impl IntoElement + use<> {
        v_flex()
            .id(("saved-work", preview.id.0 as u64))
            .overflow_y_scroll()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .px_4()
            .py_3()
            .gap_3()
            .children(self.attachment_widget())
            .children(Section::ALL.into_iter().filter_map(|group| {
                let rows = preview
                    .rows
                    .iter()
                    .filter(|row| row.section == group)
                    .collect::<Vec<_>>();
                let first = rows.first()?;
                let mut block = v_flex().flex_none().min_w_0().gap_1();
                if group != Section::Basic {
                    let closed = preview.collapsed.contains(&group);
                    let mut title = label(group.key()).to_owned();
                    if rows.len() > 1 || group == Section::Authors {
                        title.push_str(&format!("  ({})", rows.len()));
                    }
                    block = block.child(section_button(group, title, closed).on_click(
                        cx.listener(move |this, _, _, cx| {
                            if let Panel::Preview(saved) = &mut this.inspector.panel {
                                if !saved.collapsed.remove(&group) {
                                    saved.collapsed.insert(group);
                                }
                                cx.notify();
                            }
                        }),
                    ));
                    if closed {
                        if group == Section::Authors {
                            block = block.child(
                                div()
                                    .truncate()
                                    .text_size(px(13.))
                                    .text_color(rgb(MUTED))
                                    .child(format!("{} ...", first.value)),
                            );
                        }
                        return Some(block);
                    }
                }
                Some(block.children(rows.into_iter().map(preview_value)))
            }))
    }
}

pub(super) fn section_button(group: Section, title: String, closed: bool) -> Button {
    Button::new(group.key())
        .small()
        .ghost()
        .w_full()
        .justify_start()
        .bg(rgb(TINT))
        .text_color(rgb(ACCENT))
        .icon(if closed {
            IconName::ChevronRight
        } else {
            IconName::ChevronDown
        })
        .label(title)
}

fn preview_value(row: &Value) -> Div {
    let value = div()
        .min_w_0()
        .text_color(rgb(INK))
        .child(row.value.clone());
    let name = div()
        .text_color(rgb(MUTED))
        .text_size(px(13.))
        .child(row.name.clone());
    if row.section == Section::Basic && row.name == label("title") {
        return value
            .text_size(px(18.))
            .font_weight(FontWeight::SEMIBOLD)
            .pb_1();
    }
    if row.section == Section::Abstract {
        return value;
    }
    if row.section == Section::Authors {
        return h_flex()
            .items_start()
            .gap_1()
            .child(name.w(px(30.)).flex_none())
            .child(value.flex_1());
    }
    if row.name.chars().count() > 7 {
        return v_flex().gap_1().child(name).child(value);
    }
    h_flex()
        .items_start()
        .gap_2()
        .child(name.w(px(96.)).flex_none())
        .child(value.flex_1())
}
