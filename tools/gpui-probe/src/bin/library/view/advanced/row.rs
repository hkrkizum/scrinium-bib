//! Search fields use the same localized metadata names as the bibliography.

use gpui::{App, Context, Div, Entity, SharedString, Window, div, prelude::*, px};
use gpui_kit::{
    assets::IconName,
    component::{
        IndexPath, Sizable as _,
        button::{Button, ButtonVariants as _},
        h_flex,
        input::{Input, InputEvent, InputState},
        select::{SearchableVec, Select, SelectEvent, SelectItem, SelectState},
    },
};

use super::{SearchDialog, model};
use crate::label;

#[derive(Clone)]
struct Field(&'static str);

impl Field {
    fn name(&self) -> &'static str {
        match self.0 {
            "any" => label("query-all"),
            "collection" => label("query-collection"),
            "journal" => label("container"),
            "kind" => label("type"),
            "pdf" => label("query-pdf"),
            "doi" => "DOI",
            "pmid" => "PMID",
            "key" | "tag" | "abstract" | "title" | "year" | "author" => label(self.0),
            key => reference_domain::field_name_ja(key),
        }
    }

    fn hint(&self) -> &'static str {
        label(match self.0 {
            "year" => "query-year",
            "kind" => "query-kind",
            "pdf" => "query-file",
            "title" => "search-title",
            "journal" => "search-container",
            "author" => "search-author",
            "doi" => "search-doi",
            "pmid" => "search-pmid",
            "key" => "search-key",
            _ => "query-value",
        })
    }
}

impl SelectItem for Field {
    type Value = &'static str;

    fn value(&self) -> &Self::Value {
        &self.0
    }

    fn title(&self) -> SharedString {
        self.name().into()
    }

    fn matches(&self, query: &str) -> bool {
        let term = query.trim().to_ascii_lowercase();
        self.0.contains(&term) || self.name().to_ascii_lowercase().contains(&term)
    }
}

type Fields = SearchableVec<Field>;

pub(super) struct Row {
    picker: Entity<SelectState<Fields>>,
    pub(super) input: Entity<InputState>,
}

impl Row {
    pub(super) fn new(
        key: &str,
        value: String,
        window: &mut Window,
        cx: &mut Context<SearchDialog>,
    ) -> Self {
        let fields: Vec<_> = model::catalog().map(Field).collect();
        let index = fields
            .iter()
            .position(|field| field.0 == key)
            .map(IndexPath::new);
        let picker =
            cx.new(|cx| SelectState::new(Fields::from(fields), index, window, cx).searchable(true));
        let field = Field(picker.read(cx).selected_value().copied().unwrap_or("any"));
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(field.hint())
                .default_value(value)
        });
        cx.subscribe_in(
            &picker,
            window,
            |dialog, picker, event: &SelectEvent<Fields>, window, cx| {
                if let SelectEvent::Confirm(Some(key)) = event
                    && let Some(row) = dialog.rows.iter().find(|row| row.picker == *picker)
                {
                    row.input.update(cx, |input, cx| {
                        input.set_placeholder(Field(key).hint(), window, cx);
                        input.focus(window, cx);
                    });
                    dialog.rebuild(window, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &input,
            window,
            |dialog, input, event: &InputEvent, window, cx| {
                if dialog.direct || input.read(cx).is_composing() {
                    return;
                }
                match event {
                    InputEvent::Change => dialog.rebuild(window, cx),
                    InputEvent::PressEnter { .. } => dialog.apply(window, cx),
                    _ => {}
                }
            },
        )
        .detach();
        Self { picker, input }
    }

    fn field(&self, cx: &App) -> Field {
        Field(
            self.picker
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or("any"),
        )
    }

    pub(super) fn term(&self, cx: &App) -> (String, String) {
        (
            self.field(cx).0.into(),
            self.input.read(cx).value().to_string(),
        )
    }

    pub(super) fn render(&self, cx: &Context<SearchDialog>) -> Div {
        let id = self.input.entity_id();
        h_flex()
            .gap_2()
            .w_full()
            .flex_shrink_0()
            .child(
                div().w(px(207.)).child(
                    Select::new(&self.picker)
                        .accessibility_label(label("search-field"))
                        .search_placeholder(label("query-field-hint"))
                        .menu_width(px(290.))
                        .menu_max_h(px(250.))
                        .highlight_matches(true),
                ),
            )
            .child(
                div().min_w_0().flex_1().child(
                    Input::new(&self.input)
                        .aria_label(self.field(cx).name())
                        .cleanable(true),
                ),
            )
            .child(
                Button::new(("remove-term", id))
                    .small()
                    .ghost()
                    .icon(IconName::X)
                    .tooltip(label("query-remove"))
                    .accessibility_label(label("query-remove"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.rows.retain(|row| row.input.entity_id() != id);
                        this.rebuild(window, cx);
                    })),
            )
    }
}
