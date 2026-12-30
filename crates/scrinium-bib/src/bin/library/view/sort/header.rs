//! A header menu can replace the entire order or edit just one priority.
use super::{
    Context, Edit, LibraryView, PopupMenuItem, SearchSort, SortColumn, SortDirection, edit,
    editor_item, label, px,
};
use gpui::Window;
use gpui_kit::component::menu::PopupMenu;

impl LibraryView {
    pub(in crate::view) fn header_menu(
        column: Option<SortColumn>,
        cx: &Context<Self>,
    ) -> impl Fn(PopupMenu, &mut Window, &mut Context<PopupMenu>) -> PopupMenu + use<> {
        let owner = cx.entity();
        move |menu, _, cx| {
            let Some(col) = column else {
                return menu;
            };
            let view = owner.read(cx);
            let sort = view.query.sort;
            let rules = sort.rules();
            let index = rules.iter().position(|r| r.0 == col);
            let title = match index {
                Some(i) => format!("{}   {} {}", label(col.field()), label("sort-level"), i + 1),
                None => label(col.field()).into(),
            };
            let item = |name, next| {
                let owner = owner.clone();
                PopupMenuItem::new(label(name))
                    .disabled(next == sort)
                    .on_click(move |_, _, cx| owner.update(cx, |this, cx| this.sort_by(next, cx)))
            };
            let mut menu = menu
                .min_w(px(216.))
                .label(title)
                .item(item(
                    "sort-only-up",
                    SearchSort::Column(col, SortDirection::Ascending),
                ))
                .item(item(
                    "sort-only-down",
                    SearchSort::Column(col, SortDirection::Descending),
                ));
            if index.is_some() {
                menu = menu.separator();
                if rules.len() > 1 {
                    menu = menu
                        .item(item("sort-reverse", super::extend(sort, col)))
                        .item(item("sort-up", edit(sort, col, Edit::Up)))
                        .item(item("sort-down", edit(sort, col, Edit::Down)));
                }
                menu = menu.item(item("sort-remove", edit(sort, col, Edit::Remove)));
            } else if !rules.is_empty() {
                menu = menu
                    .separator()
                    .item(item(
                        "sort-add-up",
                        edit(sort, col, Edit::Set(SortDirection::Ascending)),
                    ))
                    .item(item(
                        "sort-add-down",
                        edit(sort, col, Edit::Set(SortDirection::Descending)),
                    ));
            }
            let open = view.layout.open;
            let owner = owner.clone();
            menu.separator()
                .item(editor_item(sort, owner.downgrade(), Self::sort_by))
                .item(item("sort-reset", SearchSort::Registration))
                .separator()
                .item(PopupMenuItem::new(label("columns")).checked(open).on_click(
                    move |_, _, cx| {
                        owner.update(cx, |this, cx| this.toggle_column_settings(cx));
                    },
                ))
        }
    }
}
