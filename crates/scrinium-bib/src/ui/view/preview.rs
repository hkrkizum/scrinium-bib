//! The inspector header stays visible while the selected work scrolls.

use crate::ui::theme::rgb;
use gpui::{
    Context, Div, FontWeight, KeyDownEvent, Keystroke, Modifiers, SharedString, Window, div,
    prelude::*, px,
};
use gpui_kit::{
    assets::IconName,
    base::{SelectableText, TextSelection},
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{ContextMenuExt as _, PopupMenuItem},
        v_flex,
    },
};

use super::{ACCENT, INK, LINE, MUTED, PAPER, TINT, caption, choice, heading};
use crate::ui::{
    LibraryView,
    inspector::{Intent, Panel, Preview, Section, Value},
    label,
    layout::Side,
};

impl LibraryView {
    // Library shortcuts run in the capture phase, before the GPUI Kit Copy
    // action. A drag in a preview does not necessarily move the list focus.
    pub(crate) fn copy_preview_selection(
        &self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if event.prefer_character_input
            || !matches!(self.inspector.panel, Panel::Preview(_))
            || !self.inspector_visible(window)
        {
            return false;
        }
        let Some(text) = selected_copy(&event.keystroke, || {
            TextSelection::selected_text(window, cx)
        }) else {
            return false;
        };
        crate::ui::style_clipboard::plain(text, cx);
        true
    }

    fn files_button(&self, rail: bool, cx: &Context<Self>) -> Button {
        let name = label("files-open");
        let button = Button::new("files-open")
            .small()
            .icon(IconName::Paperclip)
            .accessibility_label(name)
            .disabled(self.editor.saving)
            .on_click(cx.listener(|this, _, _, cx| this.open_files(cx)));
        if rail {
            button.ghost().tooltip(name)
        } else {
            button.outline().label(name)
        }
    }

    fn inspector_rail(&self, window: &Window, cx: &Context<Self>) -> Div {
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
            .w(px(f32::from(crate::ui::layout::RAIL)))
            .flex_none()
            .items_center()
            .bg(rgb(PAPER))
            .border_l_1()
            .border_color(rgb(LINE))
            .pt_3()
            .pb_2()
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
            .child(div().flex_1())
            .child(self.files_button(true, cx))
            .child(self.pane_toggle(Side::Right, window, cx))
    }

    pub(super) fn right_panel(&mut self, window: &gpui::Window, cx: &mut Context<Self>) -> Div {
        self.sync_detail_output(self.inspector_visible(window), cx);
        if !self.inspector_visible(window) {
            return self.inspector_rail(window, cx);
        }
        v_flex()
            .w(px(f32::from(
                self.pane_width(crate::ui::layout::Side::Right, window),
            )))
            .overflow_hidden()
            .h_full()
            .flex_shrink_0()
            .min_w_0()
            .bg(rgb(PAPER))
            .border_l_1()
            .border_color(rgb(LINE))
            .child(
                self.project_panel(cx)
                    .unwrap_or_else(|| self.inspector_content(cx)),
            )
            .child(
                h_flex()
                    .flex_none()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .p_2()
                    .justify_end()
                    .gap_2()
                    .when_some(self.project_tab(cx), |bar, tab| bar.child(tab))
                    .child(self.files_button(false, cx))
                    .child(self.pane_toggle(Side::Right, window, cx)),
            )
    }

    fn open_saved_tab(&mut self, output: bool, cx: &mut Context<Self>) {
        self.set_detail_output(output);
        if self.inspector.editing()
            && let Some(id) = self.edit_id()
        {
            self.request_detail(id, Intent::Preview);
        }
        cx.notify();
    }

    fn inspector_content(&self, cx: &Context<Self>) -> Div {
        let panel = &self.inspector.panel;
        let mut column = v_flex().flex_1().min_h_0().min_w_0();
        if matches!(panel, Panel::Registration) && self.editing.is_none() {
            return column.child(self.editor(cx));
        }
        let editing = self.inspector.editing();
        let output = self.detail_output_active();
        let busy = self.editor.saving || self.unavailable;
        let header = h_flex()
            .gap_1()
            .child(heading("detail").flex_1().min_w_0().truncate())
            .when(
                matches!(panel, Panel::Preview(saved) if self.selected == Some(saved.id)),
                |bar| {
                    bar.child(
                        Button::new("similar-open")
                            .small()
                            .ghost()
                            .icon(IconName::Search)
                            .label(label("similar-open"))
                            .tooltip(label("similar-open-tip"))
                            .accessibility_label(label("similar-open-tip"))
                            .disabled(busy)
                            .on_click(cx.listener(|this, _, _, cx| this.open_similar(cx))),
                    )
                },
            )
            .child(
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
            .flex_wrap()
            .child(
                choice("preview", !editing && !output)
                    .disabled(busy)
                    .on_click(cx.listener(|this, _, _, cx| this.open_saved_tab(false, cx))),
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
            )
            .child(
                choice("detail-output", output)
                    .disabled(busy || (!editing && !matches!(panel, Panel::Preview(_))))
                    .tooltip(label("detail-output-scope"))
                    .on_click(cx.listener(|this, _, _, cx| this.open_saved_tab(true, cx))),
            );
        let bar = if let Panel::Preview(saved) = panel
            && !output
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
            Panel::Preview(_) if output => column.child(self.detail_output(cx)),
            Panel::Preview(preview) => column.child(self.preview(preview, cx)),
            Panel::Failed => column.child(caption("detail-failed").p_4()),
            _ => column.child(caption("detail-loading").p_4()),
        }
    }

    pub(super) fn attachment_widget(
        &self,
    ) -> Option<gpui::Entity<crate::ui::files::AttachmentPanel>> {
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
            .child(self.style_menu(Some(preview.id), false, cx))
            .children(self.attachment_widget())
            .children(ordered_sections(&preview.rows).filter_map(|(group, rows)| {
                let (first_order, first) = rows.first()?;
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
                                h_flex()
                                    .min_w_0()
                                    .text_size(px(13.))
                                    .text_color(rgb(MUTED))
                                    .child(preview_field(*first_order, first, true))
                                    .child(" ..."),
                            );
                        }
                        return Some(block);
                    }
                }
                Some(
                    block.children(
                        rows.into_iter()
                            .map(|(i, row)| preview_field(i, row, false)),
                    ),
                )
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

fn selected_copy(key: &Keystroke, selected_text: impl FnOnce() -> String) -> Option<String> {
    (key.key == "c" && key.modifiers == Modifiers::control())
        .then(selected_text)
        .filter(|text| !text.is_empty())
}

// Rows are stored in source order, but copied in the displayed section order.
// Reserve two positions per field, including hidden labels, so folding a
// section never changes the identity of another selectable run.
fn ordered_sections(rows: &[Value]) -> impl Iterator<Item = (Section, Vec<(u64, &Value)>)> {
    Section::ALL
        .into_iter()
        .enumerate()
        .map(move |(section, group)| {
            let fields = rows
                .iter()
                .enumerate()
                .filter(|(_, row)| row.section == group)
                .map(|(i, row)| (2 * (section * rows.len() + i) as u64, row))
                .collect();
            (group, fields)
        })
}

fn preview_field(order: u64, row: &Value, folded: bool) -> impl IntoElement + use<> {
    // Share the displayed value, especially for long abstracts. Capture a
    // selection when the menu opens, before clicking an item clears it.
    let text = SharedString::from(row.value.clone());
    let name = row.name.clone();
    let selectable =
        SelectableText::new(("field", order + 1), text.clone()).document_order(order + 1);
    let field = if folded {
        div().min_w_0().truncate().cursor_text().child(selectable)
    } else {
        preview_value(order, row, selectable)
    };
    field
        .id(("preview-field", order))
        .context_menu(move |menu, window, cx| {
            let selected = TextSelection::selected_text(window, cx);
            let mut menu = menu.min_w(px(194.));
            if !selected.is_empty() {
                menu =
                    menu.item(PopupMenuItem::new(label("copy-selection")).on_click(
                        move |_, _, cx| crate::ui::style_clipboard::plain(selected.clone(), cx),
                    ))
                    .separator();
            }
            let value = text.clone();
            let name = name.clone();
            let text = text.clone();
            menu.item(
                PopupMenuItem::new(label("preview-copy-value")).on_click(move |_, _, cx| {
                    crate::ui::style_clipboard::plain(value.to_string(), cx)
                }),
            )
            .item(
                PopupMenuItem::new(label("preview-copy-pair")).on_click(move |_, _, cx| {
                    crate::ui::style_clipboard::plain(format!("{name}\t{text}"), cx)
                }),
            )
        })
        .occlude(true)
}

fn preview_value(order: u64, row: &Value, selectable: SelectableText) -> Div {
    let value = div()
        .min_w_0()
        .cursor_text()
        .text_color(rgb(INK))
        .child(selectable);
    let name = div()
        .cursor_text()
        .text_color(rgb(MUTED))
        .text_size(px(13.))
        .child(SelectableText::new(("field", order), row.name.clone()).document_order(order));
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

#[cfg(test)]
mod tests;
