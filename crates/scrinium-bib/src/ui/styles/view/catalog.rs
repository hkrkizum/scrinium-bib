//! The catalog and pending changes share a fixed row height and lazy list.

use std::{collections::BTreeSet, ops::Range};

use gpui::{Focusable as _, uniform_list};

use super::*;

pub(super) fn format_name(value: Option<&str>) -> &str {
    match value {
        Some("author-date") => label("style-author-date"),
        Some("author") => label("style-author"),
        Some("numeric") => label("style-number"),
        Some("note") => label("style-note"),
        Some(value) if !value.is_empty() => value,
        _ => label("style-unknown"),
    }
}

fn source_name(source: Source) -> &'static str {
    label(match source {
        Source::All => "style-all",
        Source::Favorites => "style-favorites",
        Source::Recent => "style-recent",
        Source::Builtin => "style-builtin",
        Source::Personal => "style-personal",
    })
}

fn filter_button(key: &'static str, title: &str, active: bool) -> Button {
    Button::new(key)
        .small()
        .w_full()
        .label(short(title, 14))
        .accessibility_label(label(key))
        .tooltip(format!("{}  {}", label(key), title))
        .map(|b| if active { b.primary() } else { b.outline() })
}

fn filter_cell(control: impl IntoElement) -> Div {
    div().flex_1().min_w_0().child(control)
}

impl Manager {
    fn sources(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let source = self.filters.source;
        let choices = [
            Source::All,
            Source::Favorites,
            Source::Recent,
            Source::Builtin,
            Source::Personal,
        ]
        .map(|choice| {
            let next = Filters {
                source: choice,
                ..self.filters.clone()
            };
            (
                source_name(choice).to_owned(),
                Action::Filter(next),
                choice == source,
            )
        });
        picker(
            filter_button("style-source", source_name(source), source != Source::All),
            choices.into(),
            cx,
        )
    }

    fn facet(
        &self,
        key: &'static str,
        values: BTreeSet<String>,
        field: fn(&mut Filters) -> &mut Option<String>,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let mut current = self.filters.clone();
        let selected = field(&mut current).take();
        let name = |value: &str| -> String {
            if key == "style-format" || value.is_empty() {
                format_name(Some(value)).to_owned()
            } else {
                value.into()
            }
        };
        let title = selected
            .as_deref()
            .map(name)
            .unwrap_or_else(|| label(key).into());
        let mut choices = vec![(
            format!("{}  {}", label(key), label("style-all")),
            Action::Filter(current),
            selected.is_none(),
        )];
        choices.extend(values.into_iter().map(|value| {
            let checked = selected.as_ref() == Some(&value);
            let title = name(&value);
            let mut next = self.filters.clone();
            *field(&mut next) = Some(value);
            (title, Action::Filter(next), checked)
        }));
        picker(filter_button(key, &title, selected.is_some()), choices, cx)
    }

    fn filter_header(&self, cx: &Context<Self>) -> Div {
        let search = self.search.read(cx);
        let clear = self.filters == Filters::default() && search.value().is_empty();
        h_flex()
            .px_3()
            .h(px(42.))
            .flex_none()
            .gap_2()
            .child(
                self.sidebar
                    .filters
                    .header("style-filters", label("style-filters"))
                    .flex_1()
                    .disabled(search.is_composing())
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.search.read(cx).focus_handle(cx).is_focused(window) {
                            window.blur(cx);
                        }
                        this.sidebar.filters.toggle();
                        cx.notify();
                    })),
            )
            .child(
                action("style-reset", Action::Reset, cx)
                    .ghost()
                    .label(label("style-reset"))
                    .disabled(clear || search.is_composing()),
            )
    }

    fn filters(&self, cx: &Context<Self>) -> Div {
        let mut formats = BTreeSet::new();
        let mut subjects = BTreeSet::new();
        let mut languages = BTreeSet::new();
        if let Some(catalog) = &self.catalog {
            for item in catalog.styles() {
                formats.insert(item.format.clone().unwrap_or_default());
                languages.insert(item.locale.clone().unwrap_or_default());
                if item.fields.is_empty() {
                    subjects.insert(String::new());
                } else {
                    subjects.extend(item.fields.iter().cloned());
                }
            }
        }
        v_flex()
            .flex_none()
            .gap_2()
            .px_3()
            .child(Input::new(&self.search).aria_label(label("style-search")))
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(filter_cell(self.sources(cx)))
                    .child(filter_cell(self.facet(
                        "style-format",
                        formats,
                        |f| &mut f.format,
                        cx,
                    ))),
            )
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(filter_cell(self.facet(
                        "style-subject",
                        subjects,
                        |f| &mut f.subject,
                        cx,
                    )))
                    .child(filter_cell(self.facet(
                        "style-language",
                        languages,
                        |f| &mut f.language,
                        cx,
                    ))),
            )
    }

    fn catalog_row(&self, index: usize, info: &StyleInfo, cx: &Context<Self>) -> Div {
        let reviewing = self.plan.is_some();
        let active = if reviewing {
            self.review == index
        } else {
            self.selected == info.id
        };
        let favorite = self.favorites.contains(&info.id);
        let star = label(if favorite {
            "style-remove-star"
        } else {
            "style-add-star"
        });
        let command = if reviewing {
            Action::Review(index)
        } else {
            Action::Select(info.id.clone())
        };
        let updated = info
            .updated
            .as_deref()
            .and_then(|s| s.split('T').next())
            .unwrap_or(label("style-unknown"));
        let mut date = format!("{} {}", label("style-updated"), updated);
        if let Some(parent) = &info.parent {
            let name = self.info(parent).map(|s| &s.title).unwrap_or(parent);
            date.push_str(&format!("   {} {}", label("style-owner"), name));
        }
        let summary = format!(
            "{}   {}   {}",
            format_name(info.format.as_deref()),
            info.locale.as_deref().unwrap_or(label("style-unknown")),
            label(if info.builtin {
                "style-tested"
            } else {
                "style-untested"
            })
        );
        let row = v_flex()
            .id(("style-line", index))
            .h_full()
            .justify_center()
            .gap_1()
            .min_w_0()
            .flex_1()
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, window, cx| this.act(command.clone(), window, cx)))
            .child(
                h_flex()
                    .gap_1()
                    .min_w_0()
                    .when(self.default_id == info.id, |row| {
                        row.child(
                            caption(label("style-default"))
                                .text_color(rgb(ACCENT))
                                .font_weight(FontWeight::BOLD)
                                .flex_none(),
                        )
                    })
                    .child(strong(info.title.clone()).truncate().min_w_0().flex_1()),
            )
            .child(caption(summary).truncate())
            .child(caption(date).truncate());
        h_flex()
            .h(px(86.))
            .w_full()
            .bg(rgb(if active { TINT } else { PAPER }))
            .when(!active, |row| row.hover(|row| row.bg(rgb(CANVAS))))
            .border_b_1()
            .border_color(rgb(LINE))
            .px_3()
            .gap_1()
            .child(row)
            .when(!reviewing, |row| {
                let id = info.id.clone();
                row.child(
                    Button::new(("style-favorite", index))
                        .small()
                        .ghost()
                        .icon(IconName::Star)
                        .text_color(rgb(if favorite { WARNING } else { MUTED }))
                        .when(favorite, |button| button.bg(rgb(0xffedbe)))
                        .aria_selected(favorite)
                        .accessibility_label(star)
                        .tooltip(star)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.act(Action::Favorite(id.clone()), window, cx)
                        })),
                )
            })
    }

    pub(super) fn sidebar(&self, layout: Layout, cx: &Context<Self>) -> Div {
        let pending = self.plan.is_some();
        let items = self
            .plan
            .as_ref()
            .map(|plan| {
                plan.changes
                    .iter()
                    .map(|change| change.next.clone())
                    .collect::<Vec<_>>()
            })
            .unwrap_or_else(|| self.visible(cx));
        let count = items.len();
        let bar = h_flex()
            .px_3()
            .h(px(42.))
            .flex_none()
            .gap_2()
            .map(|row| {
                if pending {
                    row.child(strong(label("style-importing")))
                } else {
                    row.child(
                        self.sidebar
                            .catalog
                            .header("style-installed", label("style-installed"))
                            .flex_1()
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar.catalog.toggle();
                                cx.notify();
                            })),
                    )
                }
            })
            .child(caption(format!("{} {}", count, label("style-count"))));
        let sections = v_flex()
            .id("style-catalog-sections")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .when(!pending, |s| s.child(self.filter_header(cx)))
            .when(self.sidebar.show_filters(pending), |s| {
                s.child(self.filters(cx))
            })
            .child(bar)
            .when(self.sidebar.show_catalog(pending), |s| {
                if count == 0 {
                    return s.when(!self.busy, |s| {
                        s.child(caption(label("style-not-found")).p_3())
                    });
                }
                s.child(
                    uniform_list(
                        ("style-list", count),
                        count,
                        cx.processor(move |this, range: Range<usize>, _, cx| {
                            range
                                .filter_map(|index| {
                                    items
                                        .get(index)
                                        .map(|info| this.catalog_row(index, info, cx))
                                })
                                .collect::<Vec<_>>()
                        }),
                    )
                    .flex_1()
                    .when(!pending, |list| {
                        list.track_scroll(&self.sidebar.catalog_scroll)
                    })
                    .min_h(px(86.))
                    .w_full(),
                )
            });
        v_flex()
            .w(px(layout.sidebar))
            .min_h_0()
            .flex_none()
            .bg(rgb(PAPER))
            .border_r_1()
            .border_color(rgb(LINE))
            .child(sections)
    }
}
