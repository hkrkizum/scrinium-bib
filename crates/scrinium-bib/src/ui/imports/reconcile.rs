//! Field-level review for matched imports, including repeated values.
use super::*;
use gpui_kit::component::checkbox::Checkbox;
use reference_domain::reconcile::{Choice, Effect, Field, Selection};

/// Localized import field prompts.
pub(super) fn text(key: &'static str) -> &'static str {
    crate::i18n::reconcile(key).unwrap_or(key)
}

fn author(value: &Author) -> String {
    match value {
        Author::Organization(name) => name.clone(),
        Author::Person { family, given } => format!("{family}, {given}"),
    }
}

fn describe(work: &Bibliography, field: Field) -> Option<(String, String)> {
    Some(match field {
        Field::Kind => (
            label("type").into(),
            crate::i18n::kind_name(work.kind).into(),
        ),
        Field::Title => (label("title").into(), work.title.clone()),
        Field::Year => (label("year").into(), work.year?.to_string()),
        Field::Container => (label("container").into(), work.container_title.clone()?),
        Field::Doi => ("DOI".into(), work.doi.clone()?),
        Field::Pmid => ("PMID".into(), work.pmid.clone()?),
        Field::Abstract => (label("abstract").into(), work.abstract_text.clone()?),
        Field::Authors => (
            text("authors").into(),
            work.authors
                .iter()
                .map(author)
                .collect::<Vec<_>>()
                .join(" / "),
        ),
        Field::Metadata(index) => {
            let field = work.metadata.get(index)?;
            let mut name = crate::i18n::field_name(&field.name).to_owned();
            if let Some(i) = field.author
                && let Some(person) = work.authors.get(i)
            {
                name = format!("{name} ({})", author(person));
            }
            (name, field.value.clone())
        }
    })
}

impl ImportView {
    fn check_field(
        &self,
        index: usize,
        row: &PreviewRow<'_>,
        choice: Choice,
        selected: &Selection,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let (name, value) = describe(&row.record.work, choice.field)?;
        let mode = text(match choice.effect {
            Effect::Fill => "fill-hint",
            Effect::Replace => "replace-hint",
            Effect::Append => "append-hint",
        });
        let row_index = self.selected;
        let active = selected.contains(&choice.field);
        let display = format!("{name}    {value}");
        let hint = display.chars().take(180).collect::<String>();
        Some(
            h_flex()
                .gap_2()
                .py_1()
                .px_2()
                .rounded_sm()
                .w_full()
                .min_w_0()
                .when(active, |line| line.bg(rgb(crate::ui::theme::TINT)))
                .child(
                    Checkbox::new(("import-field", index))
                        .accessibility_label(format!("{mode} {hint}"))
                        .tooltip(hint)
                        .checked(active)
                        .disabled(self.busy)
                        .on_change(cx.listener(move |this, value: &bool, _, cx| {
                            this.edit(row_index, Edit::Toggle(choice.field, *value), cx)
                        })),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(12.))
                        .text_color(rgb(if choice.effect == Effect::Replace {
                            WARNING
                        } else {
                            MUTED
                        }))
                        .child(mode),
                )
                .child(div().min_w_0().flex_1().truncate().child(display)),
        )
    }

    /// Show eligible choices and the preserved citation key.
    pub(super) fn reconciler(
        &self,
        review: &Review,
        row: &PreviewRow<'_>,
        cx: &Context<Self>,
    ) -> Option<Div> {
        let existing = row.existing?;
        let current = self.selected;
        let empty = Selection::new();
        let picked = review.selection(current).unwrap_or(&empty);
        let changes = row.changes(picked);
        if changes.is_empty() {
            return None;
        }
        let authors = row.record.work.authors != existing.bibliography.authors
            || row.record.work.metadata.iter().any(|m| m.author.is_some());
        let fill = row.fill_blanks();
        Some(
            v_flex()
                .gap_2()
                .p_2()
                .border_1()
                .border_color(rgb(LINE))
                .rounded_md()
                .flex_shrink_0()
                .child(
                    div()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(text("heading")),
                )
                .child(div().text_size(px(13.)).child(format!(
                    "{}   {}    {}   {}",
                    text("target"),
                    existing.citation_key.as_str(),
                    text("chosen"),
                    picked.len()
                )))
                .child(
                    div()
                        .text_color(rgb(MUTED))
                        .text_size(px(13.))
                        .child(text("explain")),
                )
                .when(authors, |panel| {
                    panel.child(
                        div()
                            .text_color(rgb(MUTED))
                            .text_size(px(13.))
                            .child(text("links")),
                    )
                })
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("import-fill")
                                .outline()
                                .small()
                                .label(text("fill"))
                                .disabled(self.busy || fill.is_empty() || *picked == fill)
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.edit(current, Edit::Fill, cx)
                                })),
                        )
                        .child(
                            Button::new("import-fields-clear")
                                .ghost()
                                .small()
                                .label(text("clear"))
                                .disabled(self.busy || picked.is_empty())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.edit(current, Edit::Clear, cx)
                                })),
                        ),
                )
                .child(
                    v_flex().w_full().children(
                        changes
                            .into_iter()
                            .enumerate()
                            .filter_map(|(i, choice)| self.check_field(i, row, choice, picked, cx)),
                    ),
                ),
        )
    }
}
