//! Replacing a draft builds fresh controls, including new undo histories.

use gpui::{App, Context, Entity, SharedString, Window, prelude::*};
use gpui_kit::component::{
    IndexPath,
    input::{InputEvent, InputState},
    select::{SearchableVec, SelectEvent, SelectItem, SelectState},
};
use reference_domain::ReferenceKind;
use std::collections::BTreeMap;

use super::{
    Preferences, Settings,
    draft::{self, Field, Issue},
};
use crate::label;

#[derive(Clone)]
pub(super) struct Choice(String, String);

impl SelectItem for Choice {
    type Value = String;
    fn value(&self) -> &Self::Value {
        &self.0
    }

    fn title(&self) -> SharedString {
        self.1.clone().into()
    }

    fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        self.0.to_lowercase().contains(&query) || self.1.to_lowercase().contains(&query)
    }
}

pub(super) fn font_choices(families: &[String], saved: &str) -> Vec<Choice> {
    let mut entries = vec![Choice(String::new(), label("prefs-default-font").into())];
    if !saved.is_empty() && !families.iter().any(|family| family == saved) {
        entries.push(Choice(
            saved.into(),
            format!("{saved} ({})", label("prefs-missing-font")),
        ));
    }
    entries.extend(
        families
            .iter()
            .map(|name| Choice(name.clone(), name.clone())),
    );
    entries
}

type Choices = SearchableVec<Choice>;
type Picker = Entity<SelectState<Choices>>;

fn picker(
    entries: Vec<Choice>,
    code: &str,
    window: &mut Window,
    cx: &mut Context<Settings>,
) -> Picker {
    let selected = entries
        .iter()
        .position(|choice| choice.0 == code)
        .map(IndexPath::new);
    let picker =
        cx.new(|cx| SelectState::new(Choices::new(entries), selected, window, cx).searchable(true));
    cx.subscribe(&picker, |this, _, event: &SelectEvent<Choices>, cx| {
        if matches!(event, SelectEvent::Confirm(_)) {
            this.changed(cx);
        }
    })
    .detach();
    picker
}

pub(super) struct Controls {
    pub(super) prefs: Preferences,
    pub(super) fields: BTreeMap<Field, Entity<InputState>>,
    pub(super) kind: Picker,
    pub(super) families: Vec<String>,
    pub(super) font: Picker,
    pub(super) search: Picker,
}

impl Controls {
    pub(super) fn new(
        prefs: &Preferences,
        window: &mut Window,
        cx: &mut Context<Settings>,
    ) -> Self {
        let fields = draft::values(prefs)
            .map(|(field, text)| {
                let input = cx.new(|cx| InputState::new(window, cx).default_value(text));
                cx.subscribe(&input, |this, _, event: &InputEvent, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.changed(cx);
                    }
                })
                .detach();
                (field, input)
            })
            .into();
        let kinds = ReferenceKind::ALL
            .iter()
            .map(|kind| {
                Choice(
                    kind.as_str().into(),
                    format!("{} / {}", kind.name_ja(), kind.name_en()),
                )
            })
            .collect();
        let search = [
            ("title", label("title")),
            ("author", label("author")),
            ("journal", label("container")),
            ("year", label("year")),
            ("doi", "DOI"),
            ("pmid", "PMID"),
            ("abstract", label("abstract")),
            ("tag", label("tag")),
            ("key", label("key")),
            ("advanced", label("advanced")),
        ]
        .map(|(code, name)| Choice(code.into(), name.to_owned()));
        let families = crate::fonts::installed(cx);
        Self {
            font: picker(
                font_choices(&families, &prefs.app.font_family),
                &prefs.app.font_family,
                window,
                cx,
            ),
            families,
            prefs: prefs.clone(),
            fields,
            kind: picker(kinds, &prefs.library.default_kind, window, cx),
            search: picker(search.into(), &prefs.app.search_field, window, cx),
        }
    }

    pub(super) fn composing(&self, cx: &App) -> bool {
        self.fields
            .values()
            .any(|input| input.read(cx).is_composing())
    }

    pub(super) fn values(&self, cx: &App) -> Result<Preferences, Issue> {
        let inputs = self
            .fields
            .iter()
            .map(|(field, input)| (*field, input.read(cx).value().to_string()));
        let mut prefs = draft::apply(&self.prefs, inputs)?;
        if let Some(kind) = self.kind.read(cx).selected_value() {
            prefs.library.default_kind.clone_from(kind);
        }
        if let Some(search) = self.search.read(cx).selected_value() {
            prefs.app.search_field.clone_from(search);
        }
        if let Some(name) = self.font.read(cx).selected_value() {
            prefs.app.font_family.clone_from(name);
        }
        Ok(prefs)
    }
}
