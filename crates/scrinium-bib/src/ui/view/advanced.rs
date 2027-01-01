//! The modal owns an isolated draft. Only applying it updates the library query.

mod export;
use crate::services::operations::query as model;
mod row;
mod saved;

use crate::ui::dock::dialog::{self as dock_dialog, Editor as _};
use std::{cell::Cell, path::PathBuf};

use crate::ui::theme::rgb;
use gpui::{
    App, Context, Div, Entity, FontWeight, ScrollHandle, WeakEntity, Window, div, prelude::*, px,
};
use gpui_kit::{
    assets::IconName,
    component::{
        Disableable as _, Sizable as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{InputEvent, Textarea, TextareaState},
        v_flex,
    },
};

use self::row::Row;
use super::{ERROR, INK, LINE, MUTED, caption, choice};
use crate::ui::{LibraryView, label, presets::Presets, worker::SearchField};

impl LibraryView {
    /// Keep the original query until the visible one-line representation changes.
    pub(crate) fn search_text(&self, cx: &App) -> String {
        model::from_bar(
            self.query.field,
            &self.query.term,
            &self.search.read(cx).value(),
        )
    }

    /// Open an isolated search draft for the current scope.
    pub(crate) fn open_search(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.search.read(cx).is_composing()
            || window.has_active_dialog(cx)
            || dock_dialog::resume::<SearchDialog>(cx)
        {
            return;
        }
        let library = cx.weak_entity();
        let text = self.search_text(cx);
        let database = self.database.clone();
        let editor =
            cx.new(|cx| SearchDialog::new(library, database, self.query.field, text, window, cx));
        dock_dialog::escape(&editor, window, cx);
        SearchDialog::present(editor, window, cx);
    }
}

impl dock_dialog::Editor for SearchDialog {
    const TITLE: &'static str = "detailed-search";
    const WIDTH: f32 = 740.;
    fn locked(&self, cx: &gpui::App) -> bool {
        self.composing(cx) || self.presets.composing(cx)
    }
    fn present(editor: Entity<Self>, window: &mut Window, cx: &mut gpui::App) {
        let first = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                editor.update(cx, |editor, cx| editor.focus(window, cx));
            }
            dialog
                .title(label(Self::TITLE))
                .centered()
                .w(px(Self::WIDTH))
                .overlay_closable(false)
                .child(editor.clone())
        });
    }
}

struct SearchDialog {
    library: WeakEntity<LibraryView>,
    directory: PathBuf,
    presets: Presets<String>,
    rows: Vec<Row>,
    scroll: ScrollHandle,
    any: bool,
    query: Entity<TextareaState>,
    direct: bool,
    copied: bool,
    export: export::Export,
}

impl SearchDialog {
    fn new(
        library: WeakEntity<LibraryView>,
        database: PathBuf,
        field: SearchField,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| {
            TextareaState::new(window, cx)
                .placeholder(label("advanced-hint"))
                .default_value(text.clone())
        });
        cx.subscribe_in(&query, window, |this, _, event: &InputEvent, _, cx| {
            if matches!(event, InputEvent::Change) {
                this.copied = false;
                this.export.changed();
                cx.notify();
            }
        })
        .detach();
        let directory = std::path::absolute(&database)
            .unwrap_or_else(|_| database.clone())
            .parent()
            .map(PathBuf::from)
            .unwrap_or_default();
        let mut dialog = Self {
            presets: Presets::new(&database, window, cx),
            library,
            directory,
            rows: Vec::new(),
            scroll: ScrollHandle::new(),
            any: false,
            query,
            direct: true,
            copied: false,
            export: export::Export::default(),
        };
        if let Some(form) = model::initial(field, &text) {
            dialog.load_rows(form, window, cx);
            if field != SearchField::Advanced {
                dialog.rebuild(window, cx);
            }
        }
        dialog
    }

    fn load_rows(&mut self, form: model::Form, window: &mut Window, cx: &mut Context<Self>) {
        self.direct = false;
        self.any = form.any;
        self.rows = form
            .terms
            .into_iter()
            .map(|term| Row::new(term, window, cx))
            .collect();
        self.scroll = ScrollHandle::new();
        cx.notify();
    }

    fn focus(&self, window: &mut Window, cx: &mut App) {
        if !self.direct
            && let Some(row) = self.rows.first()
        {
            row.focus(window, cx);
        } else {
            self.query.update(cx, |input, cx| input.focus(window, cx));
        }
    }

    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let terms = self.rows.iter().map(|row| row.term(cx));
        let text = model::expression(self.any, terms);
        self.query
            .update(cx, |query, cx| query.set_value(text, window, cx));
        self.copied = false;
        self.export.changed();
        cx.notify();
    }

    fn composing(&self, cx: &App) -> bool {
        self.query.read(cx).is_composing()
            || (!self.direct && self.rows.iter().any(|row| row.composing(cx)))
    }

    fn valid_query(&self, cx: &App) -> Option<String> {
        let text = self.query.read(cx).value();
        (!self.composing(cx) && model::valid(&text)).then(|| text.to_string())
    }

    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.composing(cx) || self.presets.composing(cx) {
            return;
        }
        let text = self.query.read(cx).value();
        if !text.trim().is_empty() && !model::valid(&text) {
            return;
        }
        let value = if text.trim().is_empty() {
            String::new()
        } else {
            text.to_string()
        };
        if self
            .library
            .update(cx, |library, cx| {
                library.reveal_search_results(window, cx);
                library.query.field = SearchField::Advanced;
                library.search.update(cx, |input, cx| {
                    input.set_placeholder(label("advanced-hint"), window, cx);
                    input.set_value(scrinium_model::form::single_line(&value), window, cx);
                });
                library.query.term = value;
                library.load(0, cx);
            })
            .is_ok()
        {
            dock_dialog::close(window, cx);
        }
    }

    fn reset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(form) = model::initial(SearchField::Title, "") {
            self.load_rows(form, window, cx);
            self.rebuild(window, cx);
            self.focus(window, cx);
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.rows.len() < model::MAX_ROWS {
            let row = Row::new(model::Term::literal("keyword", ""), window, cx);
            row.focus(window, cx);
            self.rows.push(row);
            self.scroll.scroll_to_bottom();
            cx.notify();
        }
    }

    fn builder(&self, cx: &Context<Self>) -> Div {
        let operator = |name, any| {
            choice(name, self.any == any).on_click(cx.listener(move |this, _, window, cx| {
                this.any = any;
                this.rebuild(window, cx);
            }))
        };
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_1()
                    .child(operator("query-and", false))
                    .child(operator("query-or", true))
                    .child(div().flex_1())
                    .child(caption("query-ignore")),
            )
            .child(
                v_flex()
                    .id("conditions")
                    .track_scroll(&self.scroll)
                    .overflow_y_scroll()
                    .max_h(px(210.))
                    .gap_2()
                    .p_1()
                    .children(self.rows.iter().map(|row| row.render(cx))),
            )
            .child(
                h_flex().child(
                    Button::new("query-add")
                        .small()
                        .outline()
                        .icon(IconName::Plus)
                        .label(label("query-add"))
                        .disabled(self.rows.len() >= model::MAX_ROWS)
                        .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
                ),
            )
    }

    fn mode(&self, raw_only: bool, cx: &Context<Self>) -> Div {
        h_flex()
            .gap_1()
            .border_b_1()
            .border_color(rgb(LINE))
            .pb_2()
            .child(
                choice("query-fields", !self.direct)
                    .disabled(raw_only)
                    .on_click(cx.listener(|this, _, window, cx| {
                        if this.direct
                            && let Some(form) =
                                model::initial(SearchField::Advanced, &this.query.read(cx).value())
                        {
                            this.load_rows(form, window, cx);
                            this.focus(window, cx);
                        }
                    })),
            )
            .child(
                choice("query-raw", self.direct).on_click(cx.listener(|this, _, window, cx| {
                    this.direct = true;
                    this.focus(window, cx);
                    cx.notify();
                })),
            )
            .child(div().flex_1())
            .children(dock_dialog::pin(self, cx))
            .child(
                Button::new("query-reset")
                    .small()
                    .ghost()
                    .label(label("query-reset"))
                    .on_click(cx.listener(|this, _, window, cx| this.reset(window, cx))),
            )
    }
}

impl Render for SearchDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let text = self.query.read(cx).value();
        let empty = text.trim().is_empty();
        let parsed = model::parse(&text);
        let valid = !empty && parsed.is_ok();
        let ready = !self.composing(cx);
        let raw_only = self.direct && !empty && !matches!(parsed, Ok(Some(_)));
        // Reserve one status line so an incomplete token never moves the text cursor.
        let (message, color) = if empty {
            ("query-empty", MUTED)
        } else if !valid && ready {
            (
                if text.len() > 4096 {
                    "query-long"
                } else {
                    "query-bad"
                },
                ERROR,
            )
        } else if raw_only && valid {
            ("query-raw-only", MUTED)
        } else {
            ("", MUTED)
        };
        v_flex()
            .gap_3()
            .text_color(rgb(INK))
            .child(self.presets.render(!ready, cx))
            .child(self.mode(raw_only, cx))
            .when(!self.direct, |panel| panel.child(self.builder(cx)))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label("query-preview")),
                    )
                    .child(div().flex_1())
                    .child(
                        Button::new("query-copy")
                            .small()
                            .outline()
                            .icon(IconName::Copy)
                            .label(label(if self.copied {
                                "query-copied"
                            } else {
                                "query-copy"
                            }))
                            .disabled(!valid || !ready)
                            .on_click(cx.listener(|this, _, _, cx| {
                                if let Some(text) = this.valid_query(cx) {
                                    crate::ui::style_clipboard::plain(text, cx);
                                    this.copied = true;
                                    cx.notify();
                                }
                            })),
                    )
                    .child(self.export.button(valid && ready, cx)),
            )
            .child(
                Textarea::new(&self.query)
                    .aria_label(label("query-preview"))
                    .readonly(!self.direct)
                    .h(px(if self.direct { 126. } else { 66. })),
            )
            .when(self.direct, |panel| {
                panel.child(
                    v_flex()
                        .gap_1()
                        .child(caption("query-example"))
                        .child(caption("query-guide"))
                        .child(caption("query-regex-guide"))
                        .child(caption("query-extra")),
                )
            })
            .children(self.export.status(cx))
            .child(
                h_flex()
                    .gap_2()
                    .border_t_1()
                    .border_color(rgb(LINE))
                    .pt_3()
                    .child(
                        div()
                            .flex_1()
                            .text_color(rgb(color))
                            .text_size(px(13.))
                            .child(label(message)),
                    )
                    .child(
                        Button::new("apply-query")
                            .primary()
                            .label(label(if empty { "query-unfiltered" } else { "search" }))
                            .disabled((!valid && !empty) || !ready)
                            .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
                    )
                    .child(
                        Button::new("query-cancel")
                            .outline()
                            .label(label("cancel"))
                            .on_click(
                                cx.listener(|_, _, window, cx| dock_dialog::close(window, cx)),
                            ),
                    ),
            )
    }
}
