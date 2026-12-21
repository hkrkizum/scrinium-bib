//! Live form values are independent of the active type's suggested fields.

use gpui::{App, Context, Entity, SharedString, Window, prelude::*};
use gpui_kit::component::{
    IndexPath,
    input::TextareaState,
    select::{SearchableVec, SelectEvent, SelectItem, SelectState},
};
use reference_domain::{MetadataField, ReferenceKind};

use crate::{LibraryView, editor_settings::Layout, form};

#[derive(Clone)]
pub(super) struct KindChoice(ReferenceKind);

impl SelectItem for KindChoice {
    type Value = ReferenceKind;

    fn value(&self) -> &Self::Value {
        &self.0
    }

    fn title(&self) -> SharedString {
        format!("{}  /  {}", self.0.name_ja(), self.0.name_en()).into()
    }

    fn matches(&self, query: &str) -> bool {
        let needle = query.trim().to_ascii_lowercase();
        self.0.name_ja().contains(&needle)
            || self.0.name_en().to_ascii_lowercase().contains(&needle)
            || self.0.as_str().contains(&needle)
    }
}

type Kinds = SearchableVec<KindChoice>;
pub(super) type KindPicker = Entity<SelectState<Kinds>>;

pub(super) fn picker(
    kind: ReferenceKind,
    window: &mut Window,
    cx: &mut Context<LibraryView>,
) -> KindPicker {
    let choices = ReferenceKind::ALL
        .iter()
        .copied()
        .map(KindChoice)
        .collect::<Vec<_>>();
    let index = choices.iter().position(|c| c.0 == kind).map(IndexPath::new);
    let picker =
        cx.new(|cx| SelectState::new(Kinds::from(choices), index, window, cx).searchable(true));
    cx.subscribe_in(
        &picker,
        window,
        |this, picker, event: &SelectEvent<Kinds>, window, cx| {
            if let SelectEvent::Confirm(Some(kind)) = event
                && *picker == this.editor.picker
                && !this.editor.saving
            {
                this.editor.kind = *kind;
                this.editor.metadata.configuring = false;
                this.editor
                    .metadata
                    .sync(&this.editor_settings.layout(*kind), window, cx);
                cx.notify();
            }
        },
    )
    .detach();
    picker
}

fn submitted(field: &MetadataField, value: &str, new: bool) -> Option<MetadataField> {
    if new && value.is_empty() {
        return None;
    }
    Some(MetadataField {
        name: field.name.clone(),
        value: value.to_owned(),
        author: field.author,
    })
}

pub(super) struct Row {
    pub(super) field: MetadataField,
    pub(super) input: Entity<TextareaState>,
    new: bool,
}

impl Row {
    fn new(field: MetadataField, new: bool, window: &mut Window, cx: &mut App) -> Self {
        let input = cx.new(|cx| TextareaState::new(window, cx).default_value(field.value.clone()));
        Self { field, input, new }
    }

    fn empty(key: &str, window: &mut Window, cx: &mut App) -> Self {
        Self::new(
            MetadataField {
                name: key.into(),
                value: String::new(),
                author: None,
            },
            true,
            window,
            cx,
        )
    }
}

#[derive(Default)]
pub(super) struct Fields {
    pub(super) rows: Vec<Row>,
    pub(super) configuring: bool,
    pub(super) mounted: bool,
}

impl Fields {
    pub(super) fn new(
        fields: Vec<MetadataField>,
        layout: &Layout,
        window: &mut Window,
        cx: &mut App,
    ) -> Self {
        let mut this = Self {
            mounted: !fields.is_empty(),
            rows: fields
                .into_iter()
                .map(|field| Row::new(field, false, window, cx))
                .collect(),
            configuring: false,
        };
        this.sync(layout, window, cx);
        this
    }

    pub(super) fn sync(&mut self, layout: &Layout, window: &mut Window, cx: &mut App) {
        // Keep every source field, even unknown or empty ones. Only unused
        // suggestions can disappear on type and presentation changes.
        self.rows
            .retain(|row| !row.new || !row.input.read(cx).value().is_empty());
        if layout.show_empty {
            for key in layout.offered() {
                if !self.rows.iter().any(|row| row.field.name == key) {
                    self.rows.push(Row::empty(key, window, cx));
                }
            }
        }
    }

    pub(super) fn add(&mut self, key: &str, window: &mut Window, cx: &mut App) {
        let row = Row::empty(key, window, cx);
        row.input.update(cx, |input, cx| input.focus(window, cx));
        self.rows.push(row);
    }

    pub(super) fn repeat(&mut self, index: usize, window: &mut Window, cx: &mut App) {
        if let Some(existing) = self.rows.get(index) {
            let mut row = Row::empty(&existing.field.name, window, cx);
            row.field.author = existing.field.author;
            row.input.update(cx, |input, cx| input.focus(window, cx));
            self.rows.insert(index + 1, row);
        }
    }

    pub(super) fn relink(&mut self, order: &[usize]) {
        for row in &mut self.rows {
            form::relink(std::slice::from_mut(&mut row.field), order);
        }
    }

    pub(super) fn composing(&self, cx: &App) -> bool {
        self.rows
            .iter()
            .any(|row| row.input.read(cx).is_composing())
    }

    pub(super) fn submitted(&self, cx: &App) -> Vec<MetadataField> {
        self.rows
            .iter()
            .filter_map(|row| submitted(&row.field, &row.input.read(cx).value(), row.new))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn type_picker_finds_japanese_english_and_stable_codes() {
        let chapter = KindChoice(ReferenceKind::Chapter);
        assert!(chapter.matches("\u{7ae0}"));
        assert!(chapter.matches("BOOK SEC"));
        assert!(chapter.matches("chapter"));
        assert!(!chapter.matches("Report"));
    }

    #[test]
    fn type_changes_keep_existing_fields_and_drop_only_unused_prompts() {
        let original = MetadataField {
            name: "X-note".into(),
            value: "One\r\nTwo".into(),
            author: Some(0),
        };
        assert_eq!(
            submitted(&original, &original.value, false),
            Some(original.clone())
        );
        assert_eq!(submitted(&original, "", true), None);
        let empty_source = MetadataField {
            value: String::new(),
            ..original.clone()
        };
        assert_eq!(
            submitted(&empty_source, "", false),
            Some(empty_source.clone())
        );
        assert_eq!(
            submitted(&original, "New", true),
            Some(MetadataField {
                value: "New".into(),
                ..original
            })
        );
    }
}
