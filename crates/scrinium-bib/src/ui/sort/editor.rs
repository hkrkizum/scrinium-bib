//! Stage rules in a modal. A canceled dialog never reorders a library or
//! mutates the parent Settings draft.
use super::{
    Edit, SearchSort, SortColumn, SortDirection, arrow, direction_name, edit, extend, label,
};
use crate::ui::theme::rgb;
use crate::ui::theme::{ACCENT, LINE, MUTED, TINT};
use gpui::{App, Context, Div, WeakEntity, Window, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        menu::{DropdownMenu as _, PopupMenuItem},
        v_flex,
    },
};

type Apply = Box<dyn Fn(SearchSort, &mut App)>;

struct Editor {
    draft: SearchSort,
    apply: Apply,
}

pub(super) fn open<T: 'static>(
    selected: SearchSort,
    owner: WeakEntity<T>,
    change: fn(&mut T, SearchSort, &mut Context<T>),
    window: &mut Window,
    cx: &mut App,
) {
    let panel = cx.new(|_| Editor {
        draft: selected,
        apply: Box::new(move |sort, cx| {
            if sort != selected
                && let Some(owner) = owner.upgrade()
            {
                owner.update(cx, |this, cx| change(this, sort, cx));
            }
        }),
    });
    window.open_dialog(cx, move |dialog, _, _| {
        dialog
            .title(label("sort-editor"))
            .centered()
            .w(px(532.))
            .child(panel.clone())
    });
}

impl Editor {
    fn picker(&self, current: Option<SortColumn>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let owner = cx.weak_entity();
        let used = self.draft.rules();
        let key = current.map_or("sort-add", SortColumn::field);
        Button::new(key)
            .small()
            .outline()
            .w(px(169.))
            .label(label(key))
            .when(current.is_none(), |b| b.icon(IconName::Plus))
            .dropdown_caret(true)
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(177.)).max_h(px(280.)).scrollable(true);
                for column in SortColumn::ALL {
                    if used.iter().any(|r| r.0 == column) && current != Some(column) {
                        continue;
                    }
                    let owner = owner.clone();
                    menu = menu.item(
                        PopupMenuItem::new(label(column.field()))
                            .checked(current == Some(column))
                            .on_click(move |_, _, cx| {
                                if let Some(owner) = owner.upgrade() {
                                    owner.update(cx, |this, cx| {
                                        this.draft = match current {
                                            Some(old) if old == column => this.draft,
                                            Some(old) => {
                                                edit(this.draft, old, Edit::Replace(column))
                                            }
                                            None => extend(this.draft, column),
                                        };
                                        cx.notify();
                                    });
                                }
                            }),
                    );
                }
                menu
            })
    }

    fn rule(
        &self,
        i: usize,
        last: bool,
        (column, dir): (SortColumn, SortDirection),
        cx: &Context<Self>,
    ) -> Div {
        let name = label(column.field());
        let command = |key: &'static str, change| {
            Button::new((key, i))
                .small()
                .tooltip(label(key))
                .accessibility_label(format!("{} {} {}", i + 1, name, label(key)))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.draft = edit(this.draft, column, change);
                    cx.notify();
                }))
        };
        h_flex()
            .w_full()
            .gap_2()
            .h(px(42.))
            .flex_shrink_0()
            .border_b_1()
            .border_color(rgb(LINE))
            .child(
                div()
                    .w(px(24.))
                    .py_1()
                    .rounded_md()
                    .text_center()
                    .text_color(rgb(ACCENT))
                    .bg(rgb(TINT))
                    .child((i + 1).to_string()),
            )
            .child(self.picker(Some(column), cx))
            .child(
                command("sort-change", Edit::Set(dir.reversed()))
                    .outline()
                    .w(px(94.))
                    .label(format!("{}  {}", arrow(dir), direction_name(dir)))
                    .accessibility_label(format!(
                        "{name} {}  {}",
                        direction_name(dir),
                        label("sort-change")
                    )),
            )
            .child(div().flex_1())
            .child(
                command("sort-up", Edit::Up)
                    .ghost()
                    .icon(IconName::ChevronUp)
                    .disabled(i == 0),
            )
            .child(
                command("sort-down", Edit::Down)
                    .ghost()
                    .icon(IconName::ChevronDown)
                    .disabled(last),
            )
            .child(
                command("sort-remove", Edit::Remove)
                    .ghost()
                    .icon(IconName::X),
            )
    }
}

impl Render for Editor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rules = self.draft.rules();
        let count = rules.len();
        v_flex()
            .w_full()
            .gap_3()
            .text_size(px(14.))
            .child(
                div()
                    .text_color(rgb(MUTED))
                    .child(label("sort-editor-help")),
            )
            .child(
                v_flex()
                    .id("sort-rules")
                    .w_full()
                    .max_h(px(283.))
                    .overflow_y_scroll()
                    .when(count == 0, |d| {
                        d.child(div().py_2().child(label("registered-order")))
                    })
                    .children(
                        rules
                            .into_iter()
                            .enumerate()
                            .map(|(i, rule)| self.rule(i, i + 1 == count, rule, cx)),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .when(count < SortColumn::ALL.len(), |row| {
                        row.child(self.picker(None, cx))
                    })
                    .child(div().flex_1())
                    .child(
                        Button::new("sort-clear")
                            .small()
                            .ghost()
                            .disabled(count == 0)
                            .label(label("sort-reset"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.draft = SearchSort::Registration;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(rgb(MUTED))
                    .child(label("sort-shortcut")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        Button::new("sort-apply")
                            .primary()
                            .label(label("sort-apply"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                (this.apply)(this.draft, cx);
                                window.close_dialog(cx);
                            })),
                    )
                    .child(
                        Button::new("sort-dismiss")
                            .outline()
                            .label(label("cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}
