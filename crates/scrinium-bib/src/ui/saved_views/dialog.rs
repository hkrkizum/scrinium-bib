//! Compare the current table with a named view before applying it.
use std::{collections::BTreeMap, path::PathBuf};

use crate::ui::theme::rgb;
use gpui::{App, Context, Div, FontWeight, WeakEntity, Window, div, prelude::*, px};
use gpui_kit::component::{
    Disableable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    h_flex, v_flex,
};

use super::{Area, Label, Layout, PdfFilter, SavedView, ViewLayout as _};
use crate::ui::view::SearchLabels as _;
use crate::ui::{
    LibraryView,
    config::LibraryConfig,
    form::single_line,
    label,
    presets::{Owner, Presets},
    theme::{ACCENT, ERROR, TINT},
};

struct ViewDialog {
    library: WeakEntity<LibraryView>,
    database: PathBuf,
    presets: Presets<SavedView>,
    current: Result<SavedView, &'static str>,
    labels: Vec<Label>,
    failure: Option<&'static str>,
}

impl LibraryView {
    /// Keep the current filter and draft intact until a named view is applied.
    pub(crate) fn open_saved_views(&self, window: &mut Window, cx: &mut Context<Self>) {
        if self.unavailable || window.has_active_dialog(cx) || self.search.read(cx).is_composing() {
            return;
        }
        let library = cx.weak_entity();
        let current = if self.search_text(cx) != self.query.term {
            Err("view-submit")
        } else if !self.results.scope_ready() {
            Err("view-not-ready")
        } else {
            SavedView::capture(&self.query, &self.classification.labels, &self.layout)
        };
        let panel = cx.new(|cx| ViewDialog {
            library,
            database: self.database.clone(),
            presets: Presets::new(&self.database, window, cx),
            current,
            labels: self.classification.labels.clone(),
            failure: None,
        });
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title(label("saved-views"))
                .centered()
                .w(px(740.))
                .overlay_closable(false)
                .child(panel.clone())
        });
    }

    fn apply_view(
        &mut self,
        name: &str,
        view: &SavedView,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        if self.unavailable
            || self.editor.saving
            || self.classification.busy()
            || self.search.read(cx).is_composing()
        {
            return Err("leave-busy");
        }
        if self.classification.form.is_some() {
            return Err("finish-label");
        }
        let mut query = view.query(&self.classification.labels)?;
        // Check for stale settings and persist the new layout before replacing
        // either the displayed controls or the active search.
        self.layout = view.restore_layout(&self.database, &self.layout, name)?;
        self.results.horizontal = Default::default();
        self.results.picks = Default::default();
        self.selected = None;
        self.search.update(cx, |input, cx| {
            input.set_placeholder(label(query.field.labels().1), window, cx);
            input.set_value(single_line(&query.term), window, cx);
        });
        // switch_scope handles trash transitions and increments the generation.
        let scope = query.scope;
        query.scope = self.query.scope;
        query.generation = self.query.generation;
        self.query = query;
        self.switch_scope(scope, cx);
        self.sync_attachments(cx);
        Ok(())
    }
}

impl Owner for ViewDialog {
    type Value = SavedView;
    const IDENTITIES: Option<crate::ui::presets::IdentityMap> = Some(|cfg| &mut cfg.view_ids);
    const TITLE: &'static str = "saved-views";

    fn entries(settings: &mut LibraryConfig) -> &mut BTreeMap<String, SavedView> {
        &mut settings.views
    }

    fn presets(&mut self) -> &mut Presets<SavedView> {
        &mut self.presets
    }

    fn current(&self, _: &App) -> Result<SavedView, &'static str> {
        self.current.clone()
    }

    fn restore(
        &mut self,
        _: SavedView,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Result<(), &'static str> {
        // Selecting a name shows a preview, even when a deleted scope prevents
        // applying it. This leaves rename, replacement and deletion available.
        self.failure = None;
        Ok(())
    }
}

impl ViewDialog {
    fn apply(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((name, view)) = self.presets.selected_entry() else {
            return;
        };
        let result = self.library.update(cx, |main, cx| {
            if main.database != self.database {
                return Err("preset-stale");
            }
            main.apply_view(name, view, window, cx)
        });
        match result.unwrap_or(Err("preset-stale")) {
            Ok(()) => window.close_dialog(cx),
            Err(key) => {
                self.failure = Some(key);
                cx.notify();
            }
        }
    }

    fn scope(&self, area: Area) -> String {
        match area {
            Area::All => label("all-works").into(),
            Area::Trash => label("trash").into(),
            Area::Tag(id) | Area::Collection(id) => {
                let kind = if matches!(area, Area::Tag(_)) {
                    "tags"
                } else {
                    "collections"
                };
                let name = self
                    .labels
                    .iter()
                    .find(|item| Area::of(item) == area)
                    .map_or_else(|| format!("#{id}"), |item| item.name.clone());
                format!("{}  {name}", label(kind))
            }
        }
    }

    fn preview(&self, caption: &'static str, view: &SavedView) -> Div {
        let filters = &view.filters;
        let pdf = label(match filters.pdf {
            PdfFilter::All => "pdf-all",
            PdfFilter::With => "pdf-with",
            PdfFilter::Without => "pdf-without",
        });
        let order = crate::ui::sort::preview(caption, filters.sort);
        let query = if filters.term.is_empty() {
            label("view-no-filter").into()
        } else {
            single_line(&filters.term)
        };
        let columns = view
            .columns
            .iter()
            .filter(|col| col.visible)
            .filter_map(|col| Layout::default_columns().find(|known| known.name == col.name))
            .map(|col| label(col.name))
            .collect::<Vec<_>>()
            .join(" / ");
        v_flex()
            .gap_1()
            .p_3()
            .rounded_md()
            .bg(rgb(TINT))
            .child(
                h_flex()
                    .gap_3()
                    .child(
                        div()
                            .text_color(rgb(ACCENT))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(label(caption)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.scope(filters.area)),
                    )
                    .child(pdf)
                    .child(order),
            )
            .child(
                div()
                    .truncate()
                    .child(format!("{}  {query}", label(filters.field.labels().0))),
            )
            .child(div().truncate().text_size(px(13.)).child(columns))
    }
}

impl Render for ViewDialog {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let selected = self.presets.selected_entry().map(|(_, view)| view);
        let problem = selected.and_then(|view| view.query(&self.labels).err());
        v_flex()
            .w_full()
            .gap_3()
            .text_size(px(14.))
            .child(label("view-help"))
            .child(match &self.current {
                Ok(view) => self.preview("view-current", view),
                Err(key) => div().text_color(rgb(ERROR)).child(label(key)),
            })
            .child(self.presets.render(false, cx))
            .when_some(selected, |panel, view| {
                panel.child(self.preview("view-selected", view))
            })
            .when_some(problem.or(self.failure), |panel, key| {
                panel.child(div().text_color(rgb(ERROR)).child(label(key)))
            })
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("view-apply")
                            .primary()
                            .label(label("view-apply"))
                            .disabled(selected.is_none() || problem.is_some())
                            .on_click(cx.listener(|this, _, window, cx| this.apply(window, cx))),
                    )
                    .child(
                        Button::new("view-close")
                            .outline()
                            .label(label("cancel"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    }
}
