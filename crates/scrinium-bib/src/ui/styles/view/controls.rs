//! Commands for the active selection and the active (unpinned) style.

use super::*;

const SAMPLES: [&str; 6] = [
    "style-article",
    "style-book",
    "style-chapter",
    "style-japanese",
    "style-group",
    "style-bilingual",
];

pub(super) fn selection_locked(busy: bool, reviewing: bool) -> bool {
    busy || reviewing
}

impl Manager {
    fn locked(&self) -> bool {
        selection_locked(self.busy, self.plan.is_some())
    }

    fn samples(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let selected = self.sample_kind;
        let mut choices = vec![(
            label("style-examples-all").into(),
            Action::Sample(None),
            selected.is_none(),
        )];
        choices.extend(SAMPLES.iter().enumerate().map(|(index, name)| {
            (
                label(name).into(),
                Action::Sample(Some(index)),
                selected == Some(index),
            )
        }));
        let name = selected
            .and_then(|i| SAMPLES.get(i))
            .copied()
            .unwrap_or("style-examples-all");
        let button = Button::new("style-examples")
            .small()
            .outline()
            .label(format!("{}  {}", label("style-examples"), label(name)));
        if self.locked() {
            return button.disabled(true).into_any_element();
        }
        picker(button, choices, cx).into_any_element()
    }

    pub(super) fn language(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let mut choices = Vec::new();
        let mut current = label("style-auto");
        for (locale, name) in [
            ("", "style-auto"),
            ("ja-JP", "style-ja"),
            ("en-US", "style-english-us"),
            ("en-GB", "style-english-gb"),
        ] {
            if self.locale == locale {
                current = label(name);
            }
            choices.push((
                label(name).into(),
                Action::Locale(locale.into()),
                self.locale == locale,
            ));
        }
        let button = Button::new("style-locale")
            .small()
            .outline()
            .icon(IconName::Languages)
            .accessibility_label(label("style-locale"))
            .tooltip(label("style-locale"))
            .label(current);
        if self.locked() {
            return button.disabled(true).into_any_element();
        }
        picker(button, choices, cx).into_any_element()
    }

    fn site_menu(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        use crate::ui::styles::manuscript::SiteEdit;
        let position = self.sites.range(..=self.item).count() + 1;
        let button = Button::new("site-position")
            .small()
            .outline()
            .label(format!("{} {}", label("site-position"), position))
            .accessibility_label(label("site-actions"))
            .tooltip(label("site-actions"))
            .dropdown_caret(true);
        if self.locked() {
            return button.disabled(true).into_any_element();
        }
        let owner = cx.entity();
        button
            .dropdown_menu(move |mut menu, _, cx| {
                let this = owner.read(cx);
                menu = menu.min_w(px(240.));
                for (key, edit) in [
                    ("site-repeat", SiteEdit::Repeat),
                    ("site-split", SiteEdit::Split),
                    ("site-join", SiteEdit::Join),
                    ("site-remove", SiteEdit::Remove),
                ] {
                    menu =
                        menu.item(
                            option(&owner, label(key), Action::Site(edit))
                                .disabled(!edit.available(&this.works, &this.sites, this.item)),
                        );
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn order(&self, cx: &Context<Self>) -> Div {
        let index = self.item;
        let count = self.works.len();
        let entity = cx.entity();
        let picker = Button::new("style-order")
            .small()
            .outline()
            .label(format!(
                "{}  {} / {}",
                label("style-order"),
                index + 1,
                count
            ))
            .dropdown_caret(true);
        let picker = if self.locked() {
            picker.disabled(true).into_any_element()
        } else {
            picker
                .dropdown_menu(move |mut menu, _, cx| {
                    let this = entity.read(cx);
                    menu = menu.min_w(px(300.)).max_h(px(290.)).scrollable(true);
                    let mut site = 1;
                    for (i, work) in this.works.iter().enumerate() {
                        if this.sites.contains(&i) {
                            site += 1;
                        }
                        let page = this.pages.get(i).map(String::as_str).unwrap_or_default();
                        let title = format!(
                            "{}   {} {}   {}   {}",
                            i + 1,
                            label("site-position"),
                            site,
                            short(page, 12),
                            short(&work.bibliography.title, 43)
                        );
                        menu = menu
                            .item(option(&entity, title, Action::Item(i)).checked(i == this.item));
                    }
                    menu
                })
                .into_any_element()
        };
        let mut row = h_flex().gap_1().flex_none().w_full().child(picker);
        for (key, icon, to) in [
            ("style-up", IconName::ChevronUp, index.checked_sub(1)),
            (
                "style-down",
                IconName::ChevronDown,
                (index + 1 < count).then_some(index + 1),
            ),
        ] {
            row = row.child(
                action(key, Action::Move(index, to.unwrap_or(index)), cx)
                    .ghost()
                    .icon(icon)
                    .tooltip(label(key))
                    .disabled(to.is_none() || self.locked()),
            );
        }
        if !self.sample {
            row = row.child(self.site_menu(cx));
        }
        let title = self
            .works
            .get(index)
            .map(|item| item.bibliography.title.clone())
            .unwrap_or_default();
        row.child(div().min_w_0().flex_1().truncate().child(title))
            .child(caption(label("style-locator")).flex_none())
            .child(
                div().w(px(85.)).flex_none().child(
                    Input::new(&self.locator)
                        .small()
                        .aria_label(label("style-locator-help"))
                        .disabled(self.locked()),
                ),
            )
    }

    pub(super) fn preview_controls(&self, cx: &Context<Self>) -> Div {
        let available = |action: Action| {
            self.plan.is_none()
                && action.available_for_source(self.sample, self.runtime.batch.is_some())
        };
        let pinned = self.pinned.is_some();
        let (key, icon) = if pinned {
            ("style-unpin", IconName::PinOff)
        } else {
            ("style-pin", IconName::Pin)
        };
        let options = h_flex()
            .flex_none()
            .gap_2()
            .w_full()
            .map(|bar| {
                if self.sample {
                    bar.child(self.samples(cx))
                } else {
                    bar.child(
                        strong(format!(
                            "{}  {} {}",
                            self.runtime
                                .paper
                                .as_ref()
                                .map(|p| p.name.as_str())
                                .or_else(|| self.runtime.batch.as_ref().map(|source| source.name()))
                                .unwrap_or(label("style-selection")),
                            self.works.len(),
                            label("style-count")
                        ))
                        .truncate()
                        .min_w_0(),
                    )
                }
            })
            .when(available(Action::Reload), |bar| {
                bar.child(
                    action("style-reload", Action::Reload, cx)
                        .ghost()
                        .icon(IconName::RotateCcw)
                        .label(label("style-reload"))
                        .tooltip(label(if self.runtime.batch.is_some() {
                            "style-rerun"
                        } else {
                            "style-reload-help"
                        }))
                        .disabled(self.busy),
                )
            })
            .when(available(Action::UseSelection), |bar| {
                bar.child(
                    action("style-reflect", Action::UseSelection, cx)
                        .outline()
                        .label(label("style-reflect"))
                        .tooltip(label("style-reflect-help"))
                        .disabled(self.busy),
                )
            })
            .child(div().flex_1())
            .child(self.language(cx))
            .when(self.plan.is_none(), |bar| {
                bar.child(
                    action(key, Action::Pin, cx)
                        .outline()
                        .icon(icon)
                        .label(label(key))
                        .disabled(self.busy || (!pinned && self.preview.is_none())),
                )
            });
        v_flex()
            .flex_none()
            .gap_2()
            .child(options)
            .when(!self.works.is_empty(), |panel| panel.child(self.order(cx)))
    }

    fn manage(&self, duplicate: Entity<bool>, cx: &Context<Self>) -> impl IntoElement + use<> {
        let manager = cx.entity();
        let style = self.info(&self.selected);
        let protected = style.is_none_or(|item| item.builtin);
        let missing = style.is_none();
        let button = Button::new("style-manage")
            .small()
            .outline()
            .label(label("style-manage"))
            .dropdown_caret(true);
        if self.busy {
            return button.disabled(true).into_any_element();
        }
        button
            .dropdown_menu(move |menu, _, _| {
                let duplicate = duplicate.clone();
                menu.min_w(px(216.))
                    .item(
                        option(&manager, label("style-import"), Action::Import)
                            .icon(IconName::Plus),
                    )
                    .item(
                        option(&manager, label("style-repository"), Action::Repository)
                            .icon(IconName::ExternalLink),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(label("style-duplicate"))
                            .icon(IconName::Files)
                            .disabled(missing)
                            .on_click(move |_, _, cx| {
                                duplicate.update(cx, |visible, cx| {
                                    *visible = true;
                                    cx.notify();
                                });
                            }),
                    )
                    .item(
                        option(&manager, label("style-export"), Action::Export)
                            .icon(IconName::Download)
                            .disabled(missing),
                    )
                    .item(
                        option(&manager, label("style-rollback"), Action::Rollback)
                            .icon(IconName::RotateCcw)
                            .disabled(protected),
                    )
                    .separator()
                    .item(
                        option(&manager, label("style-delete"), Action::Delete)
                            .danger()
                            .disabled(protected),
                    )
            })
            .into_any_element()
    }

    pub(super) fn duplicate_bar(&self, open: &Entity<bool>, cx: &Context<Self>) -> Div {
        let open = open.clone();
        h_flex()
            .gap_2()
            .flex_none()
            .w_full()
            .child(strong(label("style-duplicate")))
            .child(
                div().min_w_0().flex_1().child(
                    Input::new(&self.title)
                        .small()
                        .aria_label(label("style-title")),
                ),
            )
            .child(
                action("style-create", Action::Duplicate, cx)
                    .primary()
                    .label(label("style-create"))
                    .disabled(self.busy),
            )
            .child(
                Button::new("style-cancel")
                    .small()
                    .ghost()
                    .label(label("style-cancel"))
                    .on_click(move |_, _, cx| {
                        open.update(cx, |visible, cx| {
                            *visible = false;
                            cx.notify();
                        })
                    }),
            )
    }

    pub(super) fn output_menu(&self, save: bool, cx: &Context<Self>) -> impl IntoElement + use<> {
        let key = if save { "style-save" } else { "style-copy" };
        let manager = cx.entity();
        let disabled = self.busy || self.preview.is_none();
        let choices = [
            (
                Output::Citation,
                "style-copy-citation",
                "style-citation-html",
                "style-citation-txt",
                "csl-citation-rtf",
                "csl-citation-print",
            ),
            (
                Output::Bibliography,
                "style-copy-bibliography",
                "style-bibliography-html",
                "style-bibliography-txt",
                "csl-bibliography-rtf",
                "csl-bibliography-print",
            ),
        ];
        let button = Button::new(key)
            .small()
            .label(label(key))
            .icon(if save { IconName::Save } else { IconName::Copy })
            .disabled(disabled)
            .tooltip(label("style-format-loss"))
            .map(|button| {
                if save {
                    button.outline()
                } else {
                    button.primary()
                }
            })
            .dropdown_caret(true);
        if disabled {
            return button.into_any_element();
        }
        button
            .dropdown_menu(move |mut menu, _, _| {
                menu = menu.min_w(px(212.));
                for (output, copy, html, txt, rtf, print) in choices {
                    if save {
                        menu = menu
                            .item(option(&manager, label(html), Action::Save(output, true)))
                            .item(option(&manager, label(txt), Action::Save(output, false)))
                            .item(option(&manager, label(rtf), Action::Rtf(output)))
                            .item(option(&manager, label(print), Action::Print(output)));
                    } else {
                        menu = menu.item(option(&manager, label(copy), Action::Copy(output)));
                    }
                }
                menu
            })
            .into_any_element()
    }

    pub(super) fn footer(&self, duplicate: Entity<bool>, cx: &Context<Self>) -> Div {
        let bar = h_flex()
            .h(px(54.))
            .w_full()
            .flex_none()
            .px_4()
            .gap_2()
            .border_t_1()
            .border_color(rgb(LINE))
            .bg(rgb(PAPER));
        let disabled = self.busy || self.preview.is_none();
        if let Some(edit) = &self.edit {
            return bar
                .child(strong(edit.title.clone()).min_w_0().flex_1().truncate())
                .child(
                    action("style-commit", Action::CommitEdit, cx)
                        .primary()
                        .disabled(!self.ready_to_save(cx))
                        .label(label("style-commit")),
                )
                .child(
                    action("style-cancel", Action::CancelEdit, cx)
                        .ghost()
                        .disabled(self.busy)
                        .label(label("style-cancel")),
                );
        }
        if self.plan.is_some() {
            return bar
                .child(strong(label("style-importing")))
                .child(div().flex_1())
                .child(
                    action("style-confirm", Action::Confirm, cx)
                        .primary()
                        .disabled(disabled)
                        .label(label("style-confirm")),
                )
                .child(
                    action("style-cancel", Action::Cancel, cx)
                        .ghost()
                        .disabled(self.busy)
                        .label(label("style-cancel")),
                );
        }
        bar.child(self.manage(duplicate, cx))
            .child(
                action("paper-open", Action::Papers, cx)
                    .outline()
                    .icon(IconName::BookOpen)
                    .label(label("paper-open"))
                    .tooltip(label("paper-heading"))
                    .disabled(self.busy || self.catalog.is_none()),
            )
            .child(div().flex_1())
            .child(
                action("style-use", Action::UseOnce, cx)
                    .outline()
                    .disabled(disabled)
                    .label(label("style-use")),
            )
            .child(
                action("style-make-default", Action::Default, cx)
                    .outline()
                    .disabled(disabled)
                    .label(label("style-make-default")),
            )
            .child(div().w(px(1.)).h(px(20.)).bg(rgb(LINE)).mx_1())
            .child(
                action("quarto-open", Action::Quarto, cx)
                    .outline()
                    .label(label("quarto-open"))
                    .tooltip(label("quarto-heading"))
                    .disabled(self.busy || self.sample || self.works.is_empty() || self.stale(cx)),
            )
            .child(self.output_menu(false, cx))
            .child(self.output_menu(true, cx))
    }
}
