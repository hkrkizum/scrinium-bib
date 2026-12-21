//! Formatting options shared by citation and reference list templates.
use super::*;

pub(super) fn picker(
    key: &'static str,
    current: &'static str,
    disabled: bool,
    choices: Vec<(String, Edit, bool)>,
    cx: &Context<Manager>,
) -> impl IntoElement + use<> {
    let entity = cx.entity();
    let button = Button::new(key)
        .outline()
        .small()
        .accessibility_label(label(key))
        .label(current)
        .dropdown_caret(true);
    if disabled {
        return button.disabled(true).into_any_element();
    }
    button
        .dropdown_menu(move |mut menu, _, _| {
            menu = menu.min_w(px(200.)).max_h(px(320.)).scrollable(true);
            for (title, edit, selected) in &choices {
                let manager = entity.clone();
                let edit = edit.clone();
                menu = menu.item(
                    PopupMenuItem::new(title.clone())
                        .checked(*selected)
                        .on_click(move |_, window, cx| {
                            manager
                                .update(cx, |this, cx| this.update_draft(edit.clone(), window, cx))
                        }),
                );
            }
            menu
        })
        .into_any_element()
}

pub(super) fn toggle(
    key: &'static str,
    value: bool,
    edit: Edit,
    busy: bool,
    cx: &Context<Manager>,
) -> Checkbox {
    Checkbox::new(key)
        .label(label(key))
        .checked(value)
        .disabled(busy)
        .on_change(
            cx.listener(move |this, _, window, cx| this.update_draft(edit.clone(), window, cx)),
        )
}

impl Draft {
    fn input(&self, field: Field, name: &'static str, busy: bool) -> Div {
        div()
            .min_w_0()
            .flex_1()
            .when_some(self.inputs.get(&field), |row, input| {
                row.child(
                    Input::new(input)
                        .small()
                        .aria_label(label(name))
                        .disabled(busy),
                )
            })
    }

    fn pair(&self, fields: [(Field, &'static str); 2], busy: bool) -> Div {
        let mut row = h_flex().w_full().gap_2();
        for (field, name) in fields {
            row = row.child(
                v_flex()
                    .gap_1()
                    .flex_1()
                    .min_w_0()
                    .child(note(label(name)))
                    .child(h_flex().child(self.input(field, name, busy))),
            );
        }
        row
    }

    pub(super) fn affixes(&self, busy: bool) -> Div {
        self.pair([(Field::Prefix, "prefix"), (Field::Suffix, "suffix")], busy)
    }

    fn authors(&self, busy: bool, cx: &Context<Manager>) -> Div {
        let state = &self.history.current;
        let top = h_flex().child(heading("authors").flex_1());
        let section = v_flex()
            .flex_none()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(rgb(LINE));
        if !state.layout().authors {
            return section.child(top).child(note(label("author-none")));
        }
        let all = state.text(Field::First) == Some("0") && state.text(Field::Minimum) == Some("0");
        section
            .child(top.child(command("author-all", Edit::AllAuthors, cx).disabled(busy || all)))
            .child(self.pair(
                [
                    (Field::Minimum, "author-min"),
                    (Field::First, "author-first"),
                ],
                busy,
            ))
            .child(note(label("author-all-tip")))
    }

    fn publication(&self, busy: bool, cx: &Context<Manager>) -> Div {
        let options = self.history.current.options();
        let mut pages = label("range-auto");
        let choices = PAGE_RANGES
            .iter()
            .map(|&(code, key)| {
                let selected = options.page_range == code;
                if selected {
                    pages = label(key);
                }
                (label(key).to_owned(), Edit::Pages(code), selected)
            })
            .collect();
        let mut links = h_flex().gap_3();
        for (key, unsupported, flag, edit) in [
            ("show-doi", "no-doi", options.doi, Edit::Doi),
            ("show-url", "no-url", options.url, Edit::Url),
        ] {
            links = links.child(if let Some(value) = flag {
                toggle(key, value, edit, busy, cx)
            } else {
                toggle(unsupported, false, edit, true, cx).tooltip(label("unavailable"))
            });
        }
        v_flex()
            .flex_none()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(rgb(LINE))
            .child(heading("journal"))
            .child(toggle(
                "short",
                options.journal_short,
                Edit::Journal,
                busy,
                cx,
            ))
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(label("range")))
                    .child(picker("range", pages, busy, choices, cx)),
            )
            .child(links)
            .child(note(label("link-default")))
    }

    pub(super) fn style_controls(&self, busy: bool, cx: &Context<Manager>) -> Div {
        let state = &self.history.current;
        let list = state.tab == Tab::List;
        let scope = if list {
            "separator-list"
        } else {
            "separator-cite"
        };
        v_flex()
            .w_full()
            .gap_3()
            .child(h_flex().child(heading("pen").flex_1()).child(toggle(
                "raise",
                state.layout().superscript,
                Edit::Raise,
                busy,
                cx,
            )))
            .child(self.affixes(busy))
            .child(
                h_flex()
                    .gap_2()
                    .child(note(label("delimiter")))
                    .child(self.input(Field::Delimiter, "delimiter", busy))
                    .child(note(label(scope))),
            )
            .child(note(label("space")))
            .child(self.authors(busy, cx))
            .when(list, |body| body.child(self.publication(busy, cx)))
    }
}
