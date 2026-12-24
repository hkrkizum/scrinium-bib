//! The toolbar, Settings and the grid share a single ordering model.
use super::{Button, Context, PopupMenuItem, px};
use crate::{LibraryView, label};
use gpui::prelude::*;
use gpui_kit::component::{Sizable as _, menu::DropdownMenu as _};
use reference_application::{SearchSort, SortColumn, SortDirection};

pub(crate) fn arrow(direction: SortDirection) -> &'static str {
    match direction {
        SortDirection::Ascending => "\u{2191}",
        SortDirection::Descending => "\u{2193}",
    }
}

pub(crate) fn caption(sort: SearchSort) -> String {
    match sort.heading() {
        Some((column, direction)) => {
            let field = if sort == SearchSort::Title {
                label("sort-original-title")
            } else {
                label(column.field())
            };
            format!("{field} {}", arrow(direction))
        }
        None => label("registered-order").into(),
    }
}

pub(crate) fn accessible(sort: SearchSort) -> String {
    match sort.heading() {
        Some((column, direction)) => format!(
            "{} {}",
            label(column.field()),
            label(match direction {
                SortDirection::Ascending => "sort-ascending",
                SortDirection::Descending => "sort-descending",
            })
        ),
        None => label("registered-order").into(),
    }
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
        .label(caption(selected))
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
                .min_w(px(194.))
                .max_h(px(380.))
                .scrollable(true)
                .label(label("prefs-sort"))
                .item(item(
                    SearchSort::Registration,
                    caption(SearchSort::Registration),
                    selected == SearchSort::Registration,
                ));
            if let Some((active, _)) = selected.heading() {
                menu = menu.item(item(
                    selected.toggle(active),
                    label("sort-reverse").into(),
                    false,
                ));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::Layout;

    #[test]
    fn click_changes_direction_and_every_header_including_hidden_has_an_order() {
        let fields = Layout::default_columns()
            .map(|column| column.name)
            .collect::<Vec<_>>();
        assert_eq!(fields, SortColumn::ALL.map(SortColumn::field));
        for column in SortColumn::ALL {
            let first = SearchSort::Registration.toggle(column);
            let second = first.toggle(column);
            assert_eq!(second.toggle(column), first);
            assert_ne!(caption(first), caption(second));
            assert_ne!(accessible(first), accessible(second));
            let expected = if matches!(column, SortColumn::Year | SortColumn::Pdf) {
                SortDirection::Descending
            } else {
                SortDirection::Ascending
            };
            assert_eq!(first.heading(), Some((column, expected)));
        }
    }
}
