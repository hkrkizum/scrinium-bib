//! Per-type field ordering and live metadata controls.

use crate::ui::theme::rgb;
use gpui::{Bounds, Context, Div, Pixels, Window, div, prelude::*, px};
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

use super::{LINE, MUTED, caption};
use crate::ui::{
    LibraryView, editor_settings::Layout, inspector::Section, label, metadata_editor::Row,
};

// Group by presentation only. Field indices always refer to the original draft.
fn groups<'a>(keys: impl IntoIterator<Item = &'a str>) -> Vec<(Section, Vec<usize>)> {
    let mut grouped = std::collections::HashMap::<Section, Vec<usize>>::new();
    for (i, key) in keys.into_iter().enumerate() {
        grouped.entry(Section::metadata(key)).or_default().push(i);
    }
    Section::ALL
        .into_iter()
        .filter_map(|section| grouped.remove(&section).map(|rows| (section, rows)))
        .collect()
}

fn neighbors(indices: &[usize], position: usize) -> [Option<usize>; 2] {
    [
        position
            .checked_sub(1)
            .and_then(|i| indices.get(i))
            .copied(),
        indices.get(position + 1).copied(),
    ]
}

fn header_visible(children: &[Bounds<Pixels>], viewport: &Bounds<Pixels>) -> bool {
    children
        .first()
        .is_some_and(|header| header.intersects(viewport))
}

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

    pub(super) fn toggle_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.metadata.configuring = false;
        if self.editor.collapsed.is_empty()
            && !self.editor_settings.layout(self.editor.kind).collapsed
        {
            self.editor.collapsed.extend(Section::ALL);
        } else {
            self.editor.collapsed.clear();
            if self.editor_settings.layout(self.editor.kind).collapsed {
                self.configure(|layout| layout.collapsed = false, window, cx);
            }
        }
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
        // GPUI keeps peak frame allocations. Wait until the section reaches
        // the viewport before building dozens of empty registration controls.
        // Once mounted, keep their geometry, keyboard order and focus stable.
        if self.editing.is_none() && !editor.metadata.mounted && !editor.metadata.rows.is_empty() {
            return panel.on_children_prepainted(cx.processor(
                |this, bounds: Vec<Bounds<Pixels>>, window, cx| {
                    if header_visible(&bounds, &window.content_mask().bounds) {
                        this.editor.metadata.mounted = true;
                        cx.on_next_frame(window, |_, _, cx| cx.notify());
                    }
                },
            ));
        }
        let rows = &editor.metadata.rows;
        panel
            .child(self.add_field(layout.offered(), cx))
            .when(rows.is_empty(), |panel| panel.child(caption("extra-empty")))
            .children(
                groups(rows.iter().map(|row| row.field.name.as_str()))
                    .into_iter()
                    .map(|(group, ids)| {
                        self.editor_group(group, Some(ids.len()), cx, || {
                            v_flex().gap_2().children(ids.iter().enumerate().map(
                                |(position, &i)| {
                                    self.field_row(i, &rows[i], neighbors(&ids, position), cx)
                                },
                            ))
                        })
                    }),
            )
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
                    menu = menu.item(PopupMenuItem::new(crate::i18n::field_name(key)).on_click(
                        move |_, window, cx| {
                            view.update(cx, |this, cx| {
                                if !this.editor.saving {
                                    this.editor.collapsed.remove(&Section::metadata(key));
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

    fn reorder_buttons(
        &self,
        index: usize,
        adjacent: [Option<usize>; 2],
        settings: bool,
        cx: &Context<Self>,
    ) -> Div {
        let targets = [
            ("extra-up", IconName::ChevronUp, adjacent[0]),
            ("extra-down", IconName::ChevronDown, adjacent[1]),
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
                                    .label(crate::i18n::field_name(field.key))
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
                            .child(self.reorder_buttons(
                                index,
                                [
                                    index.checked_sub(1),
                                    (index + 1 < layout.fields.len()).then_some(index + 1),
                                ],
                                true,
                                cx,
                            ))
                    })),
            )
    }

    fn field_row(
        &self,
        index: usize,
        row: &Row,
        adjacent: [Option<usize>; 2],
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let field = &row.field;
        let title = crate::i18n::field_name(&field.name).to_owned();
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
                .child(self.reorder_buttons(index, adjacent, false, cx))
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

#[cfg(test)]
mod tests {
    use super::*;
    use reference_domain::ReferenceKind;

    #[test]
    fn registration_waits_for_the_extra_field_header_to_reach_the_form_viewport() {
        use gpui::{Bounds, point, size};
        let viewport = Bounds::new(point(px(910.), px(80.)), size(px(370.), px(540.)));
        let header = |y| Bounds::new(point(px(930.), px(y)), size(px(330.), px(25.)));
        assert!(!header_visible(&[], &viewport));
        assert!(!header_visible(&[header(665.)], &viewport));
        assert!(header_visible(&[header(616.)], &viewport));
        assert!(header_visible(&[header(200.)], &viewport));
    }

    #[test]
    fn grouping_keeps_author_metadata_separate_and_reorders_only_visible_siblings() {
        let sections = groups([
            "mesh",
            "affiliation",
            "issue",
            "affiliation",
            "X-tag",
            "orcid",
        ]);
        assert_eq!(
            sections,
            vec![
                (Section::Publication, vec![2]),
                (Section::Contributors, vec![1, 3, 5]),
                (Section::Subjects, vec![0]),
                (Section::Other, vec![4]),
            ]
        );
        assert_eq!(neighbors(&sections[1].1, 0), [None, Some(3)]);
        assert_eq!(neighbors(&sections[1].1, 1), [Some(1), Some(5)]);
        assert_eq!(neighbors(&sections[1].1, 2), [Some(3), None]);
    }

    #[test]
    fn first_edit_exposes_the_standard_fields_for_every_type() {
        for &kind in ReferenceKind::ALL {
            let layout = Layout::new(kind);
            assert!(layout.show_empty && !layout.collapsed);
            let offered = layout.offered();
            assert!(
                kind.recommended_fields()
                    .iter()
                    .all(|key| offered.contains(key))
            );
            let mut indices = groups(offered.iter().copied())
                .into_iter()
                .flat_map(|(_, ids)| ids)
                .collect::<Vec<_>>();
            indices.sort_unstable();
            assert_eq!(indices, (0..offered.len()).collect::<Vec<_>>());
        }
    }
}
