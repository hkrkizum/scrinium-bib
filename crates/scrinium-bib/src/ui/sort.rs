//! The toolbar, Settings and the grid share a single ordering model.
mod editor;
mod header;
mod model;
#[cfg(test)]
mod tests;

use self::model::{Edit, edit};
pub(super) use self::model::{extend, marker};
use crate::ui::{LibraryView, label};
use gpui::{Context, px};
use gpui::{WeakEntity, div, prelude::*};
use gpui_kit::component::{Sizable as _, menu::DropdownMenu as _, tooltip::Tooltip};
use gpui_kit::component::{button::Button, menu::PopupMenuItem};
use reference_application::{SearchSort, SortColumn, SortDirection};

fn arrow(direction: SortDirection) -> &'static str {
    match direction {
        SortDirection::Ascending => "\u{2191}",
        SortDirection::Descending => "\u{2193}",
    }
}

fn direction_name(direction: SortDirection) -> &'static str {
    label(match direction {
        SortDirection::Ascending => "sort-ascending",
        SortDirection::Descending => "sort-descending",
    })
}

fn describe(
    sort: SearchSort,
    direction: fn(SortDirection) -> &'static str,
    per_line: usize,
) -> String {
    if sort == SearchSort::Registration {
        return label("registered-order").into();
    }
    sort.rules()
        .into_iter()
        .map(|(column, dir)| {
            let field = if sort == SearchSort::Title {
                label("sort-original-title")
            } else {
                label(column.field())
            };
            format!("{field} {}", direction(dir))
        })
        .collect::<Vec<_>>()
        .chunks(per_line)
        .map(|line| line.join("  /  "))
        .collect::<Vec<_>>()
        .join("\n")
}

fn caption(sort: SearchSort) -> String {
    describe(sort, arrow, SortColumn::ALL.len())
}

fn tooltip(sort: SearchSort) -> String {
    describe(sort, arrow, 3)
}

pub(crate) fn preview(id: &'static str, sort: SearchSort) -> impl IntoElement {
    div()
        .id(gpui::SharedString::from(format!("order-preview-{id}")))
        .max_w(px(280.))
        .min_w_0()
        .truncate()
        .child(caption(sort))
        .tooltip(move |window, cx| Tooltip::new(tooltip(sort)).build(window, cx))
}

pub(super) fn header_name(name: &'static str, width: u16, active: bool) -> &'static str {
    label(match (name, width, active) {
        ("year", 0..72, true) => "sort-short-year",
        ("type", 0..100, true) => "sort-short-type",
        _ => name,
    })
}

pub(super) fn accessible(sort: SearchSort) -> String {
    describe(sort, direction_name, SortColumn::ALL.len())
}

fn compact(sort: SearchSort) -> String {
    if let SearchSort::Multiple(_) = sort
        && let Some((col, dir)) = sort.heading()
    {
        format!(
            "{} {}  +{}",
            label(col.field()),
            arrow(dir),
            sort.rules().len() - 1
        )
    } else {
        caption(sort)
    }
}

fn editor_item<T: 'static>(
    selected: SearchSort,
    owner: WeakEntity<T>,
    change: fn(&mut T, SearchSort, &mut Context<T>),
) -> PopupMenuItem {
    PopupMenuItem::new(format!("{}\u{2026}", label("sort-editor")))
        .on_click(move |_, window, cx| editor::open(selected, owner.clone(), change, window, cx))
}

pub(crate) fn menu<T: 'static>(
    selected: SearchSort,
    cx: &Context<T>,
    change: fn(&mut T, SearchSort, &mut Context<T>),
) -> impl IntoElement + use<T> {
    let view = cx.entity();
    Button::new("column-sort")
        .small()
        .outline()
        .w(px(190.))
        .label(compact(selected))
        .tooltip(format!("{}\n{}", tooltip(selected), label("sort-shortcut")))
        .accessibility_label(format!("{} {}", label("prefs-sort"), accessible(selected)))
        .dropdown_caret(true)
        .dropdown_menu(move |mut menu, _, _| {
            let item = |sort, title: String, checked| {
                let view = view.clone();
                PopupMenuItem::new(title)
                    .checked(checked)
                    .on_click(move |_, _, cx| view.update(cx, |this, cx| change(this, sort, cx)))
            };
            menu = menu
                .min_w(px(220.))
                .max_h(px(405.))
                .scrollable(true)
                .item(editor_item(selected, view.downgrade(), change))
                .item(item(
                    SearchSort::Registration,
                    caption(SearchSort::Registration),
                    selected == SearchSort::Registration,
                ));
            if selected != SearchSort::Registration {
                let reversed: Vec<_> = selected
                    .rules()
                    .into_iter()
                    .map(|(col, dir)| (col, dir.reversed()))
                    .collect();
                let key = if reversed.len() > 1 {
                    "sort-reverse-all"
                } else {
                    "sort-reverse"
                };
                if let Some(next) = SearchSort::from_rules(&reversed) {
                    menu = menu.item(item(next, label(key).into(), false));
                }
            }
            menu = menu.separator();
            for column in SortColumn::ALL {
                let sort = SearchSort::Registration.toggle(column);
                menu = menu.item(item(sort, caption(sort), selected == sort));
            }
            menu
        })
}

impl LibraryView {
    pub(crate) fn sort_by(&mut self, sort: SearchSort, cx: &mut Context<Self>) {
        if self.query.sort != sort {
            self.query.sort = sort;
            self.resort(cx);
        }
    }
}
