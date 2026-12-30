//! Field-level review for matched imports, including repeated values.
use super::*;
use gpui_kit::component::checkbox::Checkbox;
use reference_storage::transfer::{Choice, Effect, Field, Selection};
use std::sync::LazyLock;

/// Localized import field prompts.
pub(super) fn text(key: &'static str) -> &'static str {
    static STRINGS: LazyLock<BTreeMap<&str, &str>> = LazyLock::new(|| {
        include_str!("reconcile-ja.tsv")
            .lines()
            .filter_map(|s| s.split_once('\t'))
            .collect()
    });
    STRINGS.get(key).copied().unwrap_or(key)
}

#[derive(Clone, Copy)]
enum Edit {
    Fill,
    Toggle(Field, bool),
    Clear,
}

fn select(row: &PreviewRow, mut selected: Selection, edit: Edit) -> (Action, Selection) {
    match edit {
        Edit::Fill => selected = row.fill_blanks(),
        Edit::Clear => selected.clear(),
        Edit::Toggle(field, on) => {
            if on {
                selected.insert(field);
            } else {
                selected.remove(&field);
            }
            // Taking or dropping Authors can make a linked occurrence unavailable.
            let available = row
                .changes(&selected)
                .into_iter()
                .map(|c| c.field)
                .collect::<Selection>();
            selected.retain(|field| available.contains(field));
        }
    }
    (
        if selected.is_empty() {
            Action::Skip
        } else {
            Action::Reconcile
        },
        selected,
    )
}

fn author(value: &Author) -> String {
    match value {
        Author::Organization(name) => name.clone(),
        Author::Person { family, given } => format!("{family}, {given}"),
    }
}

fn describe(work: &Bibliography, field: Field) -> Option<(String, String)> {
    Some(match field {
        Field::Kind => (label("type").into(), work.kind.name_ja().into()),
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
            let mut name = field_name_ja(&field.name).to_owned();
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
    fn choose_fields(&mut self, index: usize, edit: Edit, cx: &mut Context<Self>) {
        if self.busy || index != self.selected {
            return;
        }
        let Some(row) = self.plan.as_ref().and_then(|plan| plan.rows.get(index)) else {
            return;
        };
        let Some(choice) = self.actions.get_mut(index) else {
            return;
        };
        let (action, picks) = select(row, self.fields.remove(&index).unwrap_or_default(), edit);
        *choice = action;
        if !picks.is_empty() {
            self.fields.insert(index, picks);
        }
        self.confirm = false;
        cx.notify();
    }

    fn check_field(
        &self,
        index: usize,
        row: &PreviewRow,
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
                .when(active, |line| line.bg(rgb(crate::view::TINT)))
                .child(
                    Checkbox::new(("import-field", index))
                        .accessibility_label(format!("{mode} {hint}"))
                        .tooltip(hint)
                        .checked(active)
                        .disabled(self.busy)
                        .on_change(cx.listener(move |this, value: &bool, _, cx| {
                            this.choose_fields(row_index, Edit::Toggle(choice.field, *value), cx)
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
    pub(super) fn reconciler(&self, row: &PreviewRow, cx: &Context<Self>) -> Option<Div> {
        let existing = row.existing.as_ref()?;
        let current = self.selected;
        let empty = Selection::new();
        let picked = self.fields.get(&current).unwrap_or(&empty);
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
                                    this.choose_fields(current, Edit::Fill, cx)
                                })),
                        )
                        .child(
                            Button::new("import-fields-clear")
                                .ghost()
                                .small()
                                .label(text("clear"))
                                .disabled(self.busy || picked.is_empty())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.choose_fields(current, Edit::Clear, cx)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_review_preserves_notes_and_resets_to_skip_when_cleared()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        drop(reference_storage::SqliteStore::open(&db)?);
        let file = dir.path().join("data.ris");
        let run = |request: Request| {
            request.run(&db, &AtomicBool::new(false), async_channel::bounded(1).0)
        };
        let preview = || Request::Preview {
            file: file.clone(),
            format: Format::Ris,
            source: "Example".to_owned(),
            root: None,
            resume: None,
        };
        std::fs::write(
            &file,
            "TY  - JOUR\nID  - A\nTI  - Local\nN1  - Private\nER  -\n",
        )?;
        let Reply::Preview(plan) = run(preview())? else {
            return Err("missing preview".into());
        };
        run(Request::Apply(
            plan,
            vec![Action::Insert],
            Selections::new(),
        ))?;
        std::fs::write(
            &file,
            "TY  - JOUR\nID  - A\nTI  - New\nAB  - Added\nER  -\n",
        )?;
        let Reply::Preview(changed) = run(preview())? else {
            return Err("missing change".into());
        };
        let row = &changed.rows[0];
        let (action, filled) = select(row, Selection::new(), Edit::Fill);
        assert_eq!(action, Action::Reconcile);
        assert_eq!(filled, Selection::from([Field::Abstract]));
        let (_, title) = select(row, filled.clone(), Edit::Toggle(Field::Title, true));
        assert_eq!(title.len(), 2);
        assert_eq!(
            select(row, title, Edit::Clear),
            (Action::Skip, Selection::new())
        );
        let Reply::Completed(summary) = run(Request::Apply(
            changed,
            vec![action],
            Selections::from([(0, filled)]),
        ))?
        else {
            return Err("missing summary".into());
        };
        assert_eq!(summary.updated, 1);
        let Reply::Preview(replay) = run(preview())? else {
            return Err("missing replay".into());
        };
        let existing = &replay.rows[0]
            .existing
            .as_ref()
            .ok_or("missing work")?
            .bibliography;
        assert_eq!(existing.title, "Local");
        assert_eq!(existing.abstract_text.as_deref(), Some("Added"));
        assert!(
            existing
                .metadata
                .iter()
                .any(|m| m.name == "notes" && m.value == "Private")
        );
        Ok(())
    }
}
