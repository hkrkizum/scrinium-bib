//! Navigation, input controls and labels for the settings pages.

use crate::theme::rgb;
use gpui::{Context, Div, FontWeight, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::Input,
    select::Select,
    switch::Switch,
    v_flex,
};

use super::{
    ACCENT, BORDER, ERROR, MUTED, Page, Preferences, Settings,
    draft::{self, Field},
};
use crate::label;

#[cfg(all(windows, target_arch = "x86_64", feature = "word"))]
#[path = "word_controls.rs"]
mod word_controls;

#[cfg(all(test, not(all(windows, target_arch = "x86_64", feature = "word"))))]
#[path = "word_state.rs"]
mod word_state;

pub(super) fn heading(key: &'static str) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(rgb(ACCENT))
        .text_size(px(15.))
        .child(label(key))
}

pub(super) fn hint(key: &'static str) -> Div {
    div()
        .text_color(rgb(MUTED))
        .text_size(px(13.))
        .child(label(key))
}

pub(super) fn rule() -> Div {
    div().w_full().h(px(1.)).my_1().bg(rgb(BORDER))
}

fn line(key: &'static str, control: impl IntoElement) -> Div {
    h_flex()
        .w_full()
        .gap_2()
        .min_h(px(29.))
        .child(div().w(px(152.)).flex_shrink_0().child(label(key)))
        .child(div().flex_1().min_w_0().child(control))
}

fn toggle(
    cx: &Context<Settings>,
    key: &'static str,
    active: bool,
    set: fn(&mut Preferences, bool),
) -> Switch {
    Switch::new(key)
        .small()
        .label(label(key))
        .checked(active)
        .on_change(cx.listener(move |this, value, _, cx| {
            set(&mut this.form.prefs, *value);
            this.changed(cx);
        }))
}

fn choices<T: Copy + 'static, const N: usize>(
    cx: &Context<Settings>,
    current: impl PartialEq<T>,
    options: [(&'static str, T); N],
    set: fn(&mut Preferences, T),
) -> Div {
    h_flex().gap_1().children(options.map(|(name, value)| {
        Button::new(name)
            .small()
            .label(label(name))
            .aria_selected(current == value)
            .map(|b| {
                if current == value {
                    b.primary()
                } else {
                    b.outline()
                }
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                set(&mut this.form.prefs, value);
                this.changed(cx);
            }))
    }))
}

impl Settings {
    pub(super) fn content(&self, cx: &Context<Self>) -> Div {
        let body = v_flex().w_full().gap_2().flex_shrink_0();
        match self.page {
            Page::General => self.general(body, cx),
            Page::Backup => self.backup(body, cx),
            Page::Alerts => self.alerts(body, cx),
            Page::Files => self.files(body, cx),
            Page::Display => self.display(body, cx),
            Page::Transfer => self.transfer_page(body, cx),
        }
    }

    fn input(&self, field: Field, key: &'static str) -> Input {
        Input::new(&self.form.fields[&field])
            .small()
            .aria_label(label(key))
    }

    fn number(&self, field: Field, key: &'static str, unit: &'static str) -> Div {
        h_flex()
            .gap_2()
            .child(div().w(px(86.)).child(self.input(field, key)))
            .child(hint(unit))
    }

    fn directory(&self, field: Field, key: &'static str, cx: &Context<Self>) -> Div {
        h_flex()
            .gap_2()
            .w_full()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(self.input(field, key).cleanable(true)),
            )
            .child(
                Button::new("prefs-directory")
                    .small()
                    .outline()
                    .label(label("prefs-browse"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_folder(field, window, cx)
                    })),
            )
    }

    fn general(&self, body: Div, cx: &Context<Self>) -> Div {
        let dirty = self.form.values(cx).as_ref().ok() != Some(&self.original);
        body.child(heading("prefs-root"))
            .child(self.directory(Field::Root, "prefs-root", cx))
            .child(hint("prefs-general-hint"))
            .child(toggle(
                cx,
                "prefs-open-last",
                self.form.prefs.app.open_last_library,
                |p, on| p.app.open_last_library = on,
            ))
            .child(line(
                "prefs-recent",
                self.number(Field::Recent, "prefs-recent", "prefs-count-unit"),
            ))
            .child(rule())
            .child(
                h_flex()
                    .justify_between()
                    .child(heading("prefs-library"))
                    .child(
                        Button::new("prefs-manage")
                            .small()
                            .outline()
                            .label(label("prefs-manage"))
                            .disabled(dirty)
                            .on_click(cx.listener(Self::manage)),
                    ),
            )
            .child(
                div()
                    .w_full()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(rgb(MUTED))
                    .child(self.database.display().to_string()),
            )
            .child(line(
                "prefs-kind",
                Select::new(&self.form.kind)
                    .small()
                    .accessibility_label(label("prefs-kind"))
                    .menu_max_h(px(220.))
                    .highlight_matches(true),
            ))
            .when(dirty, |page| page.child(hint("prefs-save-first")))
    }

    fn manage(&mut self, _: &gpui::ClickEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.busy
            && !self.composing(cx)
            && self.form.values(cx).as_ref().ok() == Some(&self.original)
            && let Some(view) = self.view.upgrade()
        {
            window.close_dialog(cx);
            view.update(cx, |main, cx| {
                main.request_leave(crate::unsaved::Leave::Switch, window, cx)
            });
        }
    }

    fn backup(&self, body: Div, cx: &Context<Self>) -> Div {
        let b = &self.form.prefs.app.backup;
        let empty = self.form.fields[&Field::Backup].read(cx).value().is_empty();
        body.child(heading("prefs-backup-dir"))
            .child(self.directory(Field::Backup, "prefs-backup-dir", cx))
            .child(hint("prefs-backup-hint"))
            .when(empty, |page| page.child(hint("prefs-no-folder")))
            .child(
                h_flex()
                    .gap_3()
                    .min_h(px(30.))
                    .child(toggle(cx, "prefs-auto", b.enabled, |p, on| {
                        p.app.backup.enabled = on
                    }))
                    .child(div().flex_1())
                    .child(hint("prefs-idle"))
                    .child(self.number(Field::Idle, "prefs-idle", "prefs-minutes")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().child(label("prefs-retain")))
                    .children(
                        [
                            (Field::Daily, "prefs-daily"),
                            (Field::Weekly, "prefs-weekly"),
                            (Field::Monthly, "prefs-monthly"),
                        ]
                        .map(|(field, key)| {
                            h_flex()
                                .gap_1()
                                .child(hint(key))
                                .child(div().w(px(58.)).child(self.input(field, key)))
                        }),
                    ),
            )
            .child(rule())
            .child(
                h_flex()
                    .justify_between()
                    .child(toggle(
                        cx,
                        "prefs-before-import",
                        b.before_bulk_import,
                        |p, on| p.app.backup.before_bulk_import = on,
                    ))
                    .child(self.number(Field::Bulk, "prefs-bulk", "prefs-more")),
            )
            .child(toggle(
                cx,
                "prefs-before-delete",
                b.before_bulk_delete,
                |p, on| p.app.backup.before_bulk_delete = on,
            ))
            .child(rule())
            .child(toggle(cx, "prefs-zip", b.zip, |p, on| {
                p.app.backup.zip = on
            }))
    }

    fn alerts(&self, body: Div, cx: &Context<Self>) -> Div {
        let app = &self.form.prefs.app;
        body.child(heading("prefs-alerts"))
            .child(toggle(cx, "prefs-notice", app.notifications, |p, on| {
                p.app.notifications = on
            }))
            .child(line(
                "prefs-delay",
                self.number(Field::Delay, "prefs-delay", "prefs-seconds"),
            ))
            .child(hint("prefs-notice-hint"))
            .child(rule())
            .child(toggle(cx, "prefs-remind", app.backup.reminder, |p, on| {
                p.app.backup.reminder = on
            }))
            .child(hint("prefs-remind-hint"))
            .child(line(
                "prefs-days",
                self.number(Field::Days, "prefs-days", "prefs-days-unit"),
            ))
            .child(line(
                "prefs-count",
                self.number(Field::Count, "prefs-count", "prefs-count-unit"),
            ))
            .child(line(
                "prefs-size",
                self.number(Field::Size, "prefs-size", "MiB"),
            ))
    }

    fn files(&self, body: Div, cx: &Context<Self>) -> Div {
        #[cfg(all(windows, target_arch = "x86_64", feature = "word"))]
        let body = self.word_controls(body, cx);
        let library = &self.form.prefs.library;
        let sample = draft::preview(
            &self.form.fields[&Field::Key].read(cx).value(),
            &self.form.fields[&Field::Pdf].read(cx).value(),
        );
        body.child(line(
            "prefs-viewer",
            choices(
                cx,
                self.form.prefs.app.external_viewer,
                [("prefs-internal", false), ("prefs-external", true)],
                |p, v| p.app.external_viewer = v,
            ),
        ))
        .child(rule())
        .child(heading("prefs-library"))
        .child(line(
            "prefs-mode",
            choices(
                cx,
                library.external_pdf,
                [("prefs-managed", false), ("prefs-link", true)],
                |p, v| p.library.external_pdf = v,
            ),
        ))
        .child(line(
            "prefs-format",
            choices(
                cx,
                library.copy_format.as_str(),
                [
                    ("prefs-copy", "key"),
                    ("prefs-at", "at"),
                    ("prefs-quarto", "quarto"),
                ],
                |p, v| p.library.copy_format = v.into(),
            ),
        ))
        .child(line("prefs-key", self.input(Field::Key, "prefs-key")))
        .child(line("prefs-pdf", self.input(Field::Pdf, "prefs-pdf")))
        .child(match sample {
            Some((key, pdf)) => div()
                .w_full()
                .truncate()
                .text_size(px(13.))
                .text_color(rgb(ACCENT))
                .child(format!("{}   {key}   /   {pdf}", label("prefs-sample"))),
            None => hint("prefs-invalid").text_color(rgb(ERROR)),
        })
        .child(hint("prefs-tokens"))
        .child(hint("prefs-tokens-pdf"))
    }

    fn display(&self, body: Div, cx: &Context<Self>) -> Div {
        use crate::theme::Mode;
        let app = &self.form.prefs.app;
        let name = self
            .form
            .font
            .read(cx)
            .selected_value()
            .unwrap_or(&app.font_family);
        let family = crate::fonts::resolve(name, &self.form.families);
        let size = draft::font_size(&self.form.fields[&Field::Font].read(cx).value())
            .unwrap_or(app.font_size);
        body.child(heading("prefs-display"))
            .child(line(
                "prefs-family",
                Select::new(&self.form.font)
                    .small()
                    .accessibility_label(label("prefs-family"))
                    .menu_max_h(px(220.))
                    .highlight_matches(true),
            ))
            .when(
                !name.is_empty() && !self.form.families.contains(name),
                |page| page.child(hint("prefs-font-fallback")),
            )
            .child(line(
                "prefs-font-preview",
                div()
                    .w_full()
                    .truncate()
                    .font_family(family.to_owned())
                    .text_size(px(f32::from(size)))
                    .child(label("prefs-font-sample")),
            ))
            .child(line(
                "prefs-font",
                self.number(Field::Font, "prefs-font", "px"),
            ))
            .child(line(
                "prefs-row",
                self.number(Field::Row, "prefs-row", "px"),
            ))
            .child(line(
                "prefs-theme",
                choices(
                    cx,
                    app.theme,
                    [("prefs-light", Mode::Light), ("prefs-dark", Mode::Dark)],
                    |p, v| p.app.theme = v,
                ),
            ))
            .child(rule())
            .child(heading("prefs-initial"))
            .child(line(
                "prefs-list",
                choices(
                    cx,
                    app.paged,
                    [("continuous", false), ("paged", true)],
                    |p, v| p.app.paged = v,
                ),
            ))
            .child(line(
                "prefs-sort",
                crate::view::sort::menu(app.sort(), cx, |this, sort, cx| {
                    this.form.prefs.app.default_sort = crate::config::order::code(sort);
                    this.changed(cx);
                }),
            ))
            .child(line(
                "prefs-search",
                Select::new(&self.form.search)
                    .small()
                    .accessibility_label(label("prefs-search"))
                    .menu_max_h(px(220.))
                    .highlight_matches(true),
            ))
    }
}
