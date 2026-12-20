//! Per-type field ordering and live metadata controls.

use gpui::{Context, Div, Window, div, prelude::*, px, rgb};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::Textarea,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
};
use reference_domain::field_name_ja;

use super::{LINE, MUTED, caption};
use crate::{LibraryView, editor_settings::Layout, label, metadata_editor::Row};

fn action(key: &'static str, icon: IconName) -> Button {
    Button::new(key)
        .small()
        .ghost()
        .icon(icon)
        .accessibility_label(label(key))
        .tooltip(label(key))
}

impl LibraryView {
    fn configure(
        &mut self,
        update: impl FnOnce(&mut Layout),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = self.editor.kind;
        if self.editor_settings.change(kind, update).is_err() {
            self.editor.message = Some("extra-settings-failure");
        }
        self.editor
            .metadata
            .sync(&self.editor_settings.layout(kind), window, cx);
        cx.notify();
    }

    pub(super) fn extended_fields(&self, cx: &Context<Self>) -> Div {
        let editor = &self.editor;
        let layout = self.editor_settings.layout(editor.kind);
        let configuring = editor.metadata.configuring;
        let (key, icon) = if layout.collapsed {
            ("extra-show", IconName::ChevronDown)
        } else {
            ("extra-hide", IconName::ChevronUp)
        };
        let header = h_flex()
            .justify_between()
            .child(
                Button::new("extra-section")
                    .ghost()
                    .small()
                    .label(label("extra-fields"))
                    .icon(icon)
                    .accessibility_label(label(key))
                    .disabled(editor.saving)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.editor.metadata.configuring = false;
                        this.configure(|layout| layout.collapsed = !layout.collapsed, window, cx);
                    })),
            )
            .child(
                Button::new("extra-config")
                    .outline()
                    .small()
                    .label(label(if configuring {
                        "extra-done"
                    } else {
                        "extra-config"
                    }))
                    .disabled(editor.saving)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.editor.metadata.configuring = !this.editor.metadata.configuring;
                        cx.notify();
                    })),
            );
        let panel = v_flex()
            .flex_none()
            .gap_2()
            .border_t_1()
            .border_color(rgb(LINE))
            .pt_2()
            .child(header);
        if configuring {
            return panel.child(self.field_settings(&layout, cx));
        }
        if layout.collapsed {
            return panel;
        }
        panel
            .when(editor.metadata.rows.is_empty(), |panel| {
                panel.child(caption("extra-empty"))
            })
            .children(
                editor
                    .metadata
                    .rows
                    .iter()
                    .enumerate()
                    .map(|(i, row)| self.field_row(i, row, cx)),
            )
            .child(self.add_field(layout.offered(), cx))
    }

    fn add_field(&self, keys: Vec<&'static str>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let view = cx.entity();
        Button::new("extra-add")
            .small()
            .outline()
            .label(label("extra-add"))
            .icon(IconName::Plus)
            .disabled(self.editor.saving || keys.is_empty())
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(206.)).max_h(px(280.)).scrollable(true);
                for &key in &keys {
                    let view = view.clone();
                    menu = menu.item(PopupMenuItem::new(field_name_ja(key)).on_click(
                        move |_, window, cx| {
                            view.update(cx, |this, cx| {
                                if !this.editor.saving {
                                    this.editor.metadata.add(key, window, cx);
                                    cx.notify();
                                }
                            });
                        },
                    ));
                }
                menu
            })
    }

    fn reorder_buttons(&self, index: usize, len: usize, settings: bool, cx: &Context<Self>) -> Div {
        let targets = [
            ("extra-up", IconName::ChevronUp, index.checked_sub(1)),
            (
                "extra-down",
                IconName::ChevronDown,
                (index + 1 < len).then_some(index + 1),
            ),
        ];
        h_flex().children(targets.map(|(key, icon, target)| {
            action(key, icon)
                .disabled(self.editor.saving || target.is_none())
                .on_click(cx.listener(move |this, _, window, cx| {
                    let Some(other) = target else { return };
                    if settings {
                        this.configure(|layout| layout.fields.swap(index, other), window, cx);
                    } else {
                        this.editor.metadata.rows.swap(index, other);
                        cx.notify();
                    }
                }))
        }))
    }

    fn field_settings(&self, layout: &Layout, cx: &Context<Self>) -> Div {
        let kind = self.editor.kind;
        v_flex()
            .gap_2()
            .child(caption("extra-settings"))
            .child(caption("extra-settings-hint"))
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        Checkbox::new("extra-prompts")
                            .checked(layout.show_empty)
                            .label(label("extra-prompts"))
                            .disabled(self.editor.saving)
                            .on_change(cx.listener(|this, checked: &bool, window, cx| {
                                this.configure(|layout| layout.show_empty = *checked, window, cx);
                            })),
                    )
                    .child(
                        Button::new("extra-reset")
                            .small()
                            .ghost()
                            .label(label("extra-reset"))
                            .disabled(self.editor.saving)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.configure(|layout| *layout = Layout::new(kind), window, cx);
                            })),
                    ),
            )
            .child(
                v_flex()
                    .id("extra-options")
                    .max_h(px(294.))
                    .overflow_y_scroll()
                    .children(layout.fields.iter().enumerate().map(|(index, field)| {
                        h_flex()
                            .id(("option", index))
                            .flex_none()
                            .justify_between()
                            .child(
                                Checkbox::new("enabled")
                                    .label(field_name_ja(field.key))
                                    .checked(field.enabled)
                                    .disabled(self.editor.saving)
                                    .on_change(cx.listener(
                                        move |this, checked: &bool, window, cx| {
                                            this.configure(
                                                |layout| layout.fields[index].enabled = *checked,
                                                window,
                                                cx,
                                            );
                                        },
                                    )),
                            )
                            .child(self.reorder_buttons(index, layout.fields.len(), true, cx))
                    })),
            )
    }

    fn field_row(&self, index: usize, row: &Row, cx: &Context<Self>) -> impl IntoElement + use<> {
        let field = &row.field;
        let title = field_name_ja(&field.name).to_owned();
        let count = self.editor.authors.len();
        let selected = field.author;
        let association = |author: Option<usize>| {
            author.map_or_else(
                || label("extra-whole").to_owned(),
                |i| format!("{} {}", label("author"), i + 1),
            )
        };
        let view = cx.entity();
        let author_menu = Button::new("association")
            .small()
            .ghost()
            .label(association(selected))
            .accessibility_label(label("extra-associate"))
            .dropdown_caret(true)
            .disabled(self.editor.saving || count == 0)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.scrollable(true).max_h(px(240.));
                for author in std::iter::once(None).chain((0..count).map(Some)) {
                    let view = view.clone();
                    menu = menu.item(
                        PopupMenuItem::new(association(author))
                            .checked(author == selected)
                            .on_click(move |_, _, cx| {
                                view.update(cx, |this, cx| {
                                    if !this.editor.saving
                                        && let Some(row) = this.editor.metadata.rows.get_mut(index)
                                    {
                                        row.field.author = author;
                                        cx.notify();
                                    }
                                });
                            }),
                    );
                }
                menu
            });
        let controls = h_flex().justify_between().child(author_menu).child(
            h_flex()
                .child(self.reorder_buttons(index, self.editor.metadata.rows.len(), false, cx))
                .child(
                    action("extra-repeat", IconName::Plus)
                        .disabled(self.editor.saving)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.editor.metadata.repeat(index, window, cx);
                            cx.notify();
                        })),
                )
                .child(
                    action("extra-remove", IconName::X)
                        .disabled(self.editor.saving)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.editor.metadata.rows.remove(index);
                            cx.notify();
                        })),
                ),
        );
        v_flex()
            .id(("metadata", row.input.entity_id()))
            .flex_none()
            .gap_1()
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(rgb(MUTED))
                    .child(title.clone()),
            )
            .child(
                Textarea::new(&row.input)
                    .aria_label(title)
                    .h(px(if field.value.contains(['\n', '\r']) {
                        88.
                    } else {
                        48.
                    }))
                    .disabled(self.editor.saving),
            )
            .child(controls)
    }
}
