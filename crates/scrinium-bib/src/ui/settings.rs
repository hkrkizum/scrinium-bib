//! Settings are staged in one modal. Only Save updates the running library.

mod controls;
mod draft;
mod pages;
#[cfg(test)]
mod tests;
mod transfer;

use crate::ui::dock::dialog::{self as dock_dialog, Editor as _};
use crate::widgets::disclosure::Disclosure;
use std::path::PathBuf;

use crate::ui::theme::rgb;
use gpui::{App, Context, Div, Entity, ScrollHandle, WeakEntity, Window, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::InputState,
        v_flex,
    },
};

use self::{controls::Controls, draft::Page};
use crate::ui::{
    LibraryView,
    config::{self, Preferences},
    label,
    theme::ACCENT,
};

const BORDER: u32 = 0xdce3e8;
const MUTED: u32 = 0x566976;
const ERROR: u32 = crate::ui::theme::ERROR;
const PAGES: [(Page, &str, IconName); 6] = [
    (Page::General, "prefs-general", IconName::BookOpen),
    (Page::Backup, "prefs-backups", IconName::HardDrive),
    (Page::Alerts, "prefs-alerts", IconName::Bell),
    (Page::Files, "prefs-files", IconName::FileText),
    (Page::Display, "prefs-display", IconName::Palette),
    (Page::Transfer, "prefs-transfer", IconName::FolderOpen),
];

impl LibraryView {
    /// Start a new draft without disturbing the open reference or search.
    pub(crate) fn open_settings(&self, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) || dock_dialog::resume::<Settings>(cx) {
            return;
        }
        let view = cx.weak_entity();
        let fresh = config::settings(&self.database);
        let loaded = fresh.is_ok();
        let original = fresh.unwrap_or_else(|_| self.prefs.clone());
        let panel = cx.new(|cx| Settings {
            view,
            database: self.database.clone(),
            page: Page::General,
            pages_group: Disclosure::default(),
            tools_group: Disclosure::default(),
            scroll: ScrollHandle::new(),
            form: Controls::new(&original, window, cx),
            original,
            file: cx
                .new(|cx| InputState::new(window, cx).placeholder(label("prefs-exchange-path"))),
            message: None,
            loaded,
            busy: false,
        });
        dock_dialog::escape(&panel, window, cx);
        Settings::present(panel, window, cx);
    }
}

impl dock_dialog::Editor for Settings {
    const TITLE: &'static str = "prefs-heading";
    const WIDTH: f32 = 822.;
    fn locked(&self, cx: &gpui::App) -> bool {
        self.busy || self.composing(cx)
    }
    fn present(panel: Entity<Self>, window: &mut Window, cx: &mut gpui::App) {
        window.open_dialog(cx, move |dialog, _, cx| {
            let busy = panel.read(cx).busy;
            dialog
                .title(label(Self::TITLE))
                .centered()
                .w(px(Self::WIDTH))
                .overlay_closable(false)
                .close_button(!busy)
                .keyboard(!busy)
                .child(panel.clone())
        });
    }
}

struct Settings {
    view: WeakEntity<LibraryView>,
    database: PathBuf,
    original: Preferences,
    form: Controls,
    page: Page,
    pages_group: Disclosure,
    tools_group: Disclosure,
    scroll: ScrollHandle,
    file: Entity<InputState>,
    message: Option<(&'static str, u32)>,
    loaded: bool,
    busy: bool,
}

impl Settings {
    fn changed(&mut self, cx: &mut Context<Self>) {
        self.message = None;
        cx.notify();
    }

    fn set_page(&mut self, page: Page) {
        self.pages_group.open();
        self.page = page;
        self.scroll = ScrollHandle::new();
    }

    fn composing(&self, cx: &App) -> bool {
        self.form.composing(cx) || self.file.read(cx).is_composing()
    }

    fn replace(
        &mut self,
        replacement: Preferences,
        message: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let prefs = draft::replace(&self.original, replacement);
        self.form = Controls::new(&prefs, window, cx);
        self.message = Some((message, ACCENT));
        cx.notify();
    }

    fn checked(&mut self, cx: &mut Context<Self>) -> Option<Preferences> {
        if self.busy || self.composing(cx) {
            return None;
        }
        match self.form.values(cx) {
            Ok(prefs) if prefs.validate().is_ok() => return Some(prefs),
            Ok(_) => self.message = Some(("prefs-invalid", ERROR)),
            Err(issue) => {
                self.set_page(issue.page);
                self.message = Some((issue.message, ERROR));
            }
        }
        cx.notify();
        None
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.loaded {
            return;
        }
        let Some(prefs) = self.checked(cx) else {
            return;
        };
        match self.view.update(cx, |view, cx| {
            view.apply_preferences(&self.original, prefs, window, cx)
        }) {
            Ok(Ok(())) => dock_dialog::close(window, cx),
            Ok(Err(error)) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                self.message = Some(("prefs-stale", ERROR));
                cx.notify();
            }
            _ => {
                self.message = Some(("prefs-save-failed", ERROR));
                cx.notify();
            }
        }
    }

    fn navigation(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        v_flex()
            .id("prefs-navigation")
            .w(px(178.))
            .flex_shrink_0()
            .h_full()
            .min_h_0()
            .overflow_y_scroll()
            .gap_1()
            .pr_3()
            .border_r_1()
            .border_color(rgb(BORDER))
            .child(
                self.pages_group
                    .header("prefs-pages", label("prefs-pages"))
                    .w_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.pages_group.toggle();
                        cx.notify();
                    })),
            )
            .when(self.pages_group.is_open(), |nav| {
                nav.children(PAGES.map(|(page, key, icon)| {
                    let active = self.page == page;
                    Button::new(key)
                        .w_full()
                        .justify_start()
                        .icon(icon)
                        .label(label(key))
                        .aria_selected(active)
                        .map(|b| if active { b.primary() } else { b.ghost() })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.set_page(page);
                            this.changed(cx);
                        }))
                }))
            })
            .child(div().flex_none().h(px(1.)).my_1().bg(rgb(BORDER)))
            .child(
                self.tools_group
                    .header("prefs-tools", label("prefs-tools"))
                    .w_full()
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.tools_group.toggle();
                        cx.notify();
                    })),
            )
            .when(self.tools_group.is_open(), |nav| {
                nav.children(self.tool_buttons(cx))
            })
    }

    fn tool_buttons(&self, cx: &Context<Self>) -> [Button; 2] {
        let locked = self.busy || self.composing(cx);
        [
            Button::new("prefs-styles")
                .w_full()
                .justify_start()
                .outline()
                .icon(IconName::BookMarked)
                .label(label("prefs-styles"))
                .tooltip(label("prefs-styles-tip"))
                .disabled(locked)
                .on_click(cx.listener(|this, _, window, cx| {
                    if let Some(view) = this.view.upgrade() {
                        view.update(cx, |main, cx| main.open_style_manager(window, cx));
                    }
                })),
            Button::new("prefs-discovery")
                .w_full()
                .justify_start()
                .outline()
                .icon(IconName::Search)
                .label(label("prefs-discovery"))
                .tooltip(label("prefs-discovery-tip"))
                .disabled(locked)
                .on_click(cx.listener(|this, _, _, cx| {
                    if let Some(view) = this.view.upgrade() {
                        view.update(cx, |main, cx| main.open_models(cx));
                    }
                })),
        ]
    }

    fn footer(&self, cx: &Context<Self>) -> Div {
        let locked = self.busy || self.composing(cx);
        let (message, color) = if self.loaded {
            self.message.unwrap_or(("", MUTED))
        } else {
            ("prefs-load-failed", ERROR)
        };
        h_flex()
            .w_full()
            .gap_2()
            .pt_3()
            .border_t_1()
            .border_color(rgb(BORDER))
            .child(
                Button::new("prefs-reset")
                    .small()
                    .ghost()
                    .icon(IconName::Undo)
                    .label(label("prefs-reset"))
                    .disabled(locked)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.replace(Preferences::default(), "prefs-defaulted", window, cx);
                    })),
            )
            .children(dock_dialog::pin(self, cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_size(px(13.))
                    .text_color(rgb(color))
                    .child(label(message)),
            )
            .child(
                Button::new("prefs-save")
                    .primary()
                    .label(label("prefs-save"))
                    .disabled(locked || !self.loaded)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            )
            .child(
                Button::new("prefs-close")
                    .outline()
                    .label(label("cancel"))
                    .disabled(self.busy)
                    .on_click(cx.listener(|_, _, window, cx| dock_dialog::close(window, cx))),
            )
    }
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let body = if self.busy {
            h_flex().justify_center().child(label("prefs-working"))
        } else {
            h_flex()
                .items_start()
                .gap_4()
                .child(self.navigation(cx))
                .child(
                    v_flex()
                        .id("prefs-content")
                        .h_full()
                        .flex_1()
                        .min_w_0()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .p_1()
                        .child(self.content(cx)),
                )
        };
        v_flex()
            .gap_3()
            .pt_1()
            .text_size(px(14.))
            .text_color(rgb(0x1c303f))
            .child(body.w_full().h(px(386.)).flex_shrink_0())
            .child(self.footer(cx))
    }
}
