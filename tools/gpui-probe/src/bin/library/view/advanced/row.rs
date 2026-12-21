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

use super::{
    SearchDialog,
    model::{self, Operator, Term},
};
use crate::label;

#[derive(Clone, Copy)]
struct Field {
    key: &'static str,
    operator: Operator,
}

impl Field {
    fn name(&self) -> &'static str {
        match self.key {
            "any" => label("query-all"),
            "collection" => label("query-collection"),
            "journal" => label("container"),
            "kind" => label("type"),
            "pdf" => label("query-pdf"),
            "doi" => "DOI",
            "pmid" => "PMID",
            "key" | "tag" | "abstract" | "title" | "year" | "author" => label(self.key),
            key => reference_domain::field_name_ja(key),
        }
    }

    fn hint(&self) -> &'static str {
        if self.operator.regex() {
            return label("query-pattern");
        }
        label(match self.key {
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
        &self.key
    }

    fn title(&self) -> SharedString {
        self.name().into()
    }

    fn matches(&self, query: &str) -> bool {
        let term = query.trim().to_ascii_lowercase();
        self.key.contains(&term) || self.name().to_ascii_lowercase().contains(&term)
    }

    fn disabled(&self) -> bool {
        !self.operator.supports(self.key)
    }
}

#[derive(Clone)]
struct Choice(Field);

impl SelectItem for Choice {
    type Value = Operator;

    fn value(&self) -> &Self::Value {
        &self.0.operator
    }

    fn title(&self) -> SharedString {
        let exact = matches!(
            self.0.key,
            "year"
                | "doi"
                | "pmid"
                | "kind"
                | "key"
                | "pdf"
                | "issn"
                | "orcid"
                | "isbn"
                | "pmcid"
                | "pii"
                | "nihmsid"
                | "arxiv"
                | "nlm-id"
        );
        label(match self.0.operator {
            Operator::Literal if exact => "query-match",
            Operator::Exclude if exact => "query-mismatch",
            Operator::Literal => "query-contains",
            Operator::Exclude => "query-excludes",
            Operator::Regex => "query-regex",
            Operator::ExcludeRegex => "query-not-regex",
            Operator::Empty if self.0.key == "pdf" => "query-unattached",
            Operator::Present if self.0.key == "pdf" => "query-attached",
            Operator::Empty => "query-blank",
            Operator::Present => "query-filled",
        })
        .into()
    }

    fn disabled(&self) -> bool {
        self.0.disabled()
    }
}

type Fields = SearchableVec<Field>;

fn fields(operator: Operator) -> Fields {
    Fields::new(
        model::catalog()
            .map(|key| Field { key, operator })
            .collect::<Vec<_>>(),
    )
}

fn operators(key: &'static str) -> Vec<Choice> {
    Operator::ALL
        .map(|operator| Choice(Field { key, operator }))
        .into()
}

pub(super) struct Row {
    picker: Entity<SelectState<Fields>>,
    operator: Entity<SelectState<Vec<Choice>>>,
    input: Entity<InputState>,
}

impl Row {
    pub(super) fn new(term: Term, window: &mut Window, cx: &mut Context<SearchDialog>) -> Self {
        let field = Field {
            key: term.field,
            operator: term.operator,
        };
        let index = model::catalog()
            .position(|key| key == term.field)
            .map(IndexPath::new);
        let picker = cx
            .new(|cx| SelectState::new(fields(term.operator), index, window, cx).searchable(true));
        let index = Operator::ALL
            .iter()
            .position(|&op| op == term.operator)
            .map(IndexPath::new);
        let operator = cx.new(|cx| SelectState::new(operators(term.field), index, window, cx));
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(field.hint())
                .default_value(term.value)
        });
        cx.subscribe_in(
            &picker,
            window,
            |dialog, picker, event: &SelectEvent<Fields>, window, cx| {
                if !dialog.direct
                    && let SelectEvent::Confirm(Some(key)) = event
                    && let Some(row) = dialog.rows.iter().find(|row| row.picker == *picker)
                {
                    row.operator
                        .update(cx, |state, cx| state.set_items(operators(key), window, cx));
                    row.focus(window, cx);
                    dialog.rebuild(window, cx);
                }
            },
        )
        .detach();
        cx.subscribe_in(
            &operator,
            window,
            |dialog, picker, event: &SelectEvent<Vec<Choice>>, window, cx| {
                if !dialog.direct
                    && let SelectEvent::Confirm(Some(operator)) = event
                    && let Some(row) = dialog.rows.iter().find(|row| row.operator == *picker)
                {
                    row.picker.update(cx, |state, cx| {
                        state.set_items(fields(*operator), window, cx)
                    });
                    row.focus(window, cx);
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
        Self {
            picker,
            operator,
            input,
        }
    }

    fn field(&self, cx: &App) -> Field {
        Field {
            key: self
                .picker
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or("any"),
            operator: self
                .operator
                .read(cx)
                .selected_value()
                .copied()
                .unwrap_or_default(),
        }
    }

    pub(super) fn focus(&self, window: &mut Window, cx: &mut App) {
        let field = self.field(cx);
        if field.operator.takes_value() {
            self.input.update(cx, |input, cx| {
                input.set_placeholder(field.hint(), window, cx);
                input.focus(window, cx);
            });
        } else {
            self.operator
                .update(cx, |state, cx| state.focus(window, cx));
        }
    }

    pub(super) fn composing(&self, cx: &App) -> bool {
        self.field(cx).operator.takes_value() && self.input.read(cx).is_composing()
    }

    pub(super) fn term(&self, cx: &App) -> Term {
        let field = self.field(cx);
        Term {
            field: field.key,
            operator: field.operator,
            value: self.input.read(cx).value().to_string(),
        }
    }

    pub(super) fn render(&self, cx: &Context<SearchDialog>) -> Div {
        let id = self.input.entity_id();
        let field = self.field(cx);
        h_flex()
            .gap_2()
            .w_full()
            .flex_shrink_0()
            .child(
                div().w(px(190.)).child(
                    Select::new(&self.picker)
                        .accessibility_label(label("search-field"))
                        .search_placeholder(label("query-field-hint"))
                        .menu_width(px(290.))
                        .menu_max_h(px(250.))
                        .highlight_matches(true),
                ),
            )
            .child(
                div().w(px(152.)).child(
                    Select::new(&self.operator)
                        .accessibility_label(label("query-operator"))
                        .menu_width(px(176.)),
                ),
            )
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .when(field.operator.takes_value(), |cell| {
                        cell.child(
                            Input::new(&self.input)
                                .aria_label(field.name())
                                .cleanable(true),
                        )
                    }),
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
