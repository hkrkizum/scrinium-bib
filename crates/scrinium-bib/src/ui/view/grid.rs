//! Compact table with a stable scroll range and a separate page comparison mode.
mod resize;
mod row_menu;
mod scroll;

use super::{ACCENT, LINE, MUTED, TINT, caption};
use crate::ui::theme::rgb;
use crate::ui::{
    LibraryView, label,
    layout::{Column, Layout},
};
use gpui::{Context, Div, FontWeight, ScrollStrategy, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Selectable as _, Sizable as _,
        button::{Button, ButtonGroup, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        menu::ContextMenuExt as _,
        v_flex,
    },
};
use reference_application::{ListPdf, ListRow};
use reference_domain::{Label, LabelId, LabelKind};

fn tag_text(labels: &[Label], ids: &[LabelId]) -> String {
    let mut names = ids
        .iter()
        .filter_map(|id| {
            labels
                .iter()
                .find(|l| l.id == *id && l.kind == LabelKind::Tag)
        })
        .map(|l| l.name.as_str())
        .collect::<Vec<_>>();
    names.sort_unstable();
    names.join(", ")
}

const MARKER: f32 = 16.;
const CHECK: f32 = 26.;

impl Layout {
    fn grid_width(&self) -> f32 {
        // Keep the original scroll range while shrinking a column at the far
        // right. Otherwise GPUI moves the scroll origin underneath the pointer.
        MARKER
            + CHECK
            + self
                .columns
                .iter()
                .filter(|col| col.visible)
                .map(|col| f32::from(self.column_width(col).max(col.width)))
                .sum::<f32>()
    }
}

impl LibraryView {
    fn field_text(&self, row: &ListRow, field: &str) -> String {
        match field {
            "title" => row.title.clone(),
            "lead" => row.author.clone(),
            "publication" => row.container.clone(),
            "year" => row.year.clone(),
            "key" => row.key.clone(),
            "DOI" => row.doi.clone(),
            "PMID" => row.pmid.clone(),
            "type" => crate::i18n::kind_name(row.kind).into(),
            "volume" => row.volume.clone(),
            "issue" => row.issue.clone(),
            "pages" => row.pages.clone(),
            "pdf" => match row.pdf {
                ListPdf::Main => label("list-pdf-main").into(),
                ListPdf::Supplement => label("list-pdf-supplement").into(),
                ListPdf::Other => label("list-pdf-other").into(),
                ListPdf::Unresolved => label("list-pdf-unresolved").into(),
                ListPdf::None => String::new(),
            },
            "tag" => tag_text(&self.classification.labels, &row.labels),
            _ => String::new(),
        }
    }

    pub(super) fn grid_row(&self, index: usize, cx: &Context<Self>) -> gpui::AnyElement {
        let Some(row) = self.results.get(index) else {
            return div()
                .h(px(f32::from(self.prefs.app.row_height)))
                .w_full()
                .border_b_1()
                .border_color(rgb(LINE))
                .into_any_element();
        };
        let id = row.id;
        let active = self.selected == Some(id);
        let checked = self.classification.selection.checked.contains(&id);
        let selected = self.results.picks.contains(id);
        let target = row_menu::Target::new(self.query.generation, index, row);
        let owner = cx.entity();
        h_flex()
            .id(("row", id.0 as u64))
            .w_full()
            .h(px(f32::from(self.prefs.app.row_height)))
            .text_size(px(f32::from(self.prefs.app.font_size)))
            .border_b_1()
            .border_color(rgb(LINE))
            .cursor_pointer()
            .hover(|s| s.bg(rgb(crate::ui::theme::HOVER)))
            .when(selected || checked, |r| r.bg(rgb(TINT)))
            .child(
                div()
                    .w(px(MARKER))
                    .flex_shrink_0()
                    .text_color(rgb(ACCENT))
                    .child(if active {
                        ">"
                    } else if selected {
                        "*"
                    } else {
                        ""
                    }),
            )
            .child(
                div().w(px(CHECK)).flex_shrink_0().child(
                    Checkbox::new("check")
                        .checked(checked)
                        .accessibility_label(label("select-work"))
                        .on_change(cx.listener(move |this, value: &bool, _, cx| {
                            this.classification.selection.set(id, *value);
                            cx.notify();
                        })),
                ),
            )
            .children(self.layout.columns.iter().filter(|c| c.visible).map(|col| {
                div()
                    .w(px(f32::from(self.layout.column_width(col))))
                    .flex_shrink_0()
                    .px_1()
                    .truncate()
                    .child(self.field_text(row, col.name))
                    .when(active, |d| d.font_weight(FontWeight::SEMIBOLD))
            }))
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    if this.results.ids.get(index) != Some(&id) {
                        return;
                    }
                    if this.query.in_trash() {
                        this.classification.selection.set(id, !checked);
                    }
                    let modifiers = event.modifiers();
                    this.select_row(index, modifiers.shift, modifiers.control, window, cx);
                }),
            )
            .context_menu(move |menu, _, cx| target.menu(&owner, menu, cx))
            .occlude(true)
            .into_any_element()
    }

    pub(super) fn grid_header(&self, cx: &Context<Self>) -> Div {
        let target = if self.results.paged {
            self.results.start..self.results.start + self.results.rows.len()
        } else {
            self.results.visible.clone()
        };
        let ids = self.results.ids.get(target).unwrap_or_default();
        let count = ids
            .iter()
            .filter(|id| self.classification.selection.checked.contains(id))
            .count();
        let ready = self.results.current().is_some() && !ids.is_empty() && !self.results.pending;
        let ids = ids.to_vec();
        h_flex()
            .h(px(32.))
            .w_full()
            .flex_shrink_0()
            .text_size(px(12.))
            .bg(rgb(0xf5f8fa))
            .text_color(rgb(MUTED))
            .border_b_1()
            .border_color(rgb(LINE))
            .child(div().w(px(MARKER)).flex_shrink_0())
            .child(
                div().w(px(CHECK)).flex_shrink_0().child(
                    Checkbox::new("select-visible")
                        .checked(ready && count == ids.len())
                        .indeterminate(count > 0 && count < ids.len())
                        .disabled(!ready)
                        .accessibility_label(label("pick-all"))
                        .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                            for &id in &ids {
                                this.classification.selection.set(id, *checked);
                            }
                            cx.notify();
                        })),
                ),
            )
            .children(
                self.layout
                    .columns
                    .iter()
                    .filter(|c| c.visible)
                    .map(|col| self.column_header(col, cx)),
            )
    }

    pub(super) fn modes(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let paged = self.results.paged;
        let mode = |key, active| {
            Button::new(key)
                .label(label(key))
                .selected(active)
                .map(|b| if active { b.primary() } else { b.outline() })
        };
        h_flex()
            .id("table-toolbar")
            .role(gpui::Role::Toolbar)
            .aria_label(label("toolbar-table"))
            .flex_wrap()
            .gap_2()
            .px_2()
            .py_1()
            .flex_shrink_0()
            .child(
                Button::new("columns")
                    .small()
                    .ghost()
                    .icon(IconName::Settings)
                    .label(label(if self.layout.open { "done" } else { "columns" }))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_column_settings(cx))),
            )
            .child(super::sort::menu(self.query.sort, cx, Self::sort_by))
            .child(div().flex_1().min_w_0())
            .child(
                ButtonGroup::new("list-mode")
                    .small()
                    .child(mode("continuous", !paged))
                    .child(mode("paged", paged))
                    .on_click(cx.listener(|this, buttons: &Vec<usize>, window, cx| {
                        let next = buttons.contains(&1);
                        if next != this.results.paged {
                            let index = this
                                .selected
                                .and_then(|id| this.results.rank(id))
                                .unwrap_or(this.results.visible.start);
                            this.set_paged(next, window, cx);
                            this.list_scroll = gpui::UniformListScrollHandle::new();
                            if this.results.current().is_some_and(|p| !p.ids.is_empty()) {
                                this.reveal(index, ScrollStrategy::Top, cx);
                            } else {
                                cx.notify();
                            }
                        }
                    })),
            )
    }
    pub(super) fn settings(
        &self,
        window: &gpui::Window,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        v_flex()
            .id("column-settings")
            .h(px(164.))
            .flex_shrink_0()
            .overflow_y_scroll()
            .p_2()
            .gap_1()
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_2()
                    .child(caption("pane-widths"))
                    .children(
                        [
                            crate::ui::layout::Side::Left,
                            crate::ui::layout::Side::Right,
                        ]
                        .map(|side| {
                            let width = self.pane_width(side, window);
                            h_flex()
                                .gap_1()
                                .children([false, true].map(|wider| {
                                    Button::new(("pane", side as usize * 2 + wider as usize))
                                        .small()
                                        .outline()
                                        .label(if wider { "+" } else { "-" })
                                        .disabled(width <= crate::ui::layout::RAIL)
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.step_pane(side, wider, window);
                                            cx.notify();
                                        }))
                                }))
                                .child(width.to_string())
                        }),
                    ),
            )
            .children(self.layout.columns.iter().enumerate().map(|(index, col)| {
                h_flex()
                    .gap_1()
                    .child(
                        div().w(px(128.)).child(
                            Checkbox::new(("show", index))
                                .label(label(col.name))
                                .disabled(col.name == "title")
                                .checked(col.visible)
                                .on_change(cx.listener(move |this, value: &bool, _, cx| {
                                    this.layout.columns[index].visible = *value;
                                    cx.notify();
                                })),
                        ),
                    )
                    .children([false, true].map(|down| {
                        let (key, icon, edge) = if down {
                            (
                                "column-down",
                                IconName::ChevronDown,
                                index + 1 == self.layout.columns.len(),
                            )
                        } else {
                            ("column-up", IconName::ChevronUp, index == 0)
                        };
                        Button::new((key, index))
                            .outline()
                            .small()
                            .icon(icon)
                            .disabled(edge)
                            .tooltip(label(key))
                            .accessibility_label(format!("{} {}", label(col.name), label(key)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if this.layout.move_column(index, down).is_err() {
                                    this.results.notice = Some("action-failed");
                                }
                                cx.notify();
                            }))
                    }))
                    .child(
                        div()
                            .w(px(40.))
                            .text_right()
                            .child(self.layout.column_width(col).to_string()),
                    )
                    .children([false, true].map(|wider| {
                        let key = if wider {
                            "column-grow"
                        } else {
                            "column-shrink"
                        };
                        Button::new((key, index))
                            .outline()
                            .small()
                            .label(if wider { "+" } else { "-" })
                            .tooltip(label(key))
                            .accessibility_label(format!("{} {}", label(col.name), label(key)))
                            .disabled(if wider {
                                col.width >= Column::MAX_WIDTH
                            } else {
                                col.width <= Column::MIN_WIDTH
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let width = &mut this.layout.columns[index].width;
                                *width = if wider {
                                    (*width + 12).min(Column::MAX_WIDTH)
                                } else {
                                    (*width - 12).max(Column::MIN_WIDTH)
                                };
                                cx.notify();
                            }))
                    }))
            }))
    }
}

#[cfg(test)]
mod tests {
    use reference_domain::{Label, LabelId, LabelKind};

    #[test]
    fn displayed_tags_follow_name_order_and_exclude_collections() {
        let labels = [
            ("Z", LabelKind::Tag),
            ("A", LabelKind::Collection),
            ("B", LabelKind::Tag),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (name, kind))| Label {
            id: LabelId(i as i64),
            name: name.into(),
            kind,
        })
        .collect::<Vec<_>>();
        let ids = [LabelId(0), LabelId(1), LabelId(2)];
        assert_eq!(super::tag_text(&labels, &ids), "B, Z");
        assert_eq!(super::tag_text(&labels, &ids[1..2]), "");
    }
}
