//! Project-local definition and cell forms. Validation also runs in SQLite's
//! writer transaction, including values from reports detached since preview.
use super::*;
use reference_domain::worksheet::Observation;

const KINDS: [(FieldKind, &str); 8] = [
    (FieldKind::Text, "text"),
    (FieldKind::Number, "number"),
    (FieldKind::Single, "single"),
    (FieldKind::Multiple, "multiple"),
    (FieldKind::Date, "date"),
    (FieldKind::Check, "check"),
    (FieldKind::Url, "url"),
    (FieldKind::Reference, "reference"),
];

fn kind_label(kind: FieldKind) -> &'static str {
    KINDS
        .iter()
        .find_map(|&(k, s)| (k == kind).then(|| t(s)))
        .unwrap_or_default()
}

pub(super) struct Definition {
    previous: Option<Field>,
    kind: FieldKind,
    hidden: bool,
}

#[derive(Clone)]
pub(super) struct Edit {
    pub event: ResearchEvent,
    pub field: Field,
    pub previous: Observation,
    title: String,
    targets: Vec<ReportId>,
    page: usize,
    query: String,
}

impl Edit {
    pub(super) fn new(row: &ResearchRow, field: &Field, book: &Book) -> Self {
        Self {
            event: row.latest.clone(),
            title: row.title.clone(),
            targets: Vec::new(),
            page: 0,
            query: String::new(),
            field: field.clone(),
            previous: Observation::read(&book.cells, &book.revisions, row.latest.report, field.id),
        }
    }

    pub(super) fn request(&self) -> Box<data::CellEdit> {
        Box::new(data::CellEdit {
            event: self.event.clone(),
            field: self.field.clone(),
            previous: self.previous.clone(),
        })
    }
}

pub(super) fn toggle(current: &str, choice: &str) -> String {
    let mut choices: Vec<_> = current
        .split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if choices.contains(&choice) {
        choices.retain(|&s| s != choice);
    } else {
        choices.push(choice);
    }
    choices.join(", ")
}

impl Book {
    pub(super) fn incompatible(&self, id: FieldId, spec: &FieldSpec) -> Vec<String> {
        self.cells
            .iter()
            .filter_map(|(&(_, key), value)| {
                if key == id
                    && !spec.accepts(value)
                    && let Cell::Value(raw) = value
                {
                    Some(raw.clone())
                } else {
                    None
                }
            })
            .collect()
    }
}

impl Desk {
    fn edit_field(&mut self, field: Option<Field>, w: &mut Window, cx: &mut Context<Self>) {
        let spec = field.as_ref().map(|f| f.spec.clone()).unwrap_or_else(|| {
            let mut s = FieldSpec::new("", FieldKind::Text);
            s.position = self
                .data
                .book
                .as_ref()
                .and_then(|b| b.fields.iter().map(|f| f.spec.position).max())
                .map_or(0, |n| n.saturating_add(1));
            s
        });
        self.form(
            Mode::Definition(Box::new(Definition {
                previous: field,
                kind: spec.kind,
                hidden: spec.hidden,
            })),
            &[
                &spec.name,
                &spec.unit,
                &spec.choices.join(", "),
                &spec.description,
                &spec.position.to_string(),
            ],
            w,
            cx,
        );
    }

    pub(super) fn fields(&self, cx: &Context<Self>) -> Div {
        let mut panel = v_flex().gap_2().child(heading(t("fields"))).child(
            h_flex()
                .gap_2()
                .child(
                    button("new-field", t("new-field"), cx, |d, w, cx| {
                        d.edit_field(None, w, cx)
                    })
                    .primary(),
                )
                .child(back(cx)),
        );
        if let Some(book) = &self.data.book {
            for (i, f) in book.fields.iter().enumerate() {
                let field = f.clone();
                panel = panel.child(
                    h_flex()
                        .p_2()
                        .gap_2()
                        .border_b_1()
                        .border_color(rgb(LINE))
                        .child(muted(format!("#{}", f.spec.position)))
                        .child(div().flex_1().child(f.spec.name.clone()))
                        .child(muted(kind_label(f.spec.kind)))
                        .child(muted(f.spec.unit.clone()))
                        .when(f.spec.hidden, |r| r.child(muted(t("hidden"))))
                        .child(button(("edit-field", i), t("edit"), cx, move |d, w, cx| {
                            d.edit_field(Some(field.clone()), w, cx)
                        })),
                );
            }
        }
        panel
    }

    fn save_definition(&mut self, cx: &mut Context<Self>) {
        let Mode::Definition(draft) = &self.mode else {
            return;
        };
        let mut spec = FieldSpec::new(&self.value(0, cx), draft.kind);
        spec.unit = self.value(1, cx);
        spec.description = self.value(3, cx);
        spec.hidden = draft.hidden;
        if matches!(draft.kind, FieldKind::Single | FieldKind::Multiple) {
            spec.choices = self
                .value(2, cx)
                .split(',')
                .map(|s| s.trim().to_owned())
                .collect();
        }
        let Ok(position) = self.value(4, cx).parse() else {
            return self.fail(t("position-error"), cx);
        };
        spec.position = position;
        if !spec.is_valid() {
            return self.fail(t("invalid"), cx);
        }
        if let (Some(previous), Some(book)) = (&draft.previous, &self.data.book) {
            let invalid = book.incompatible(previous.id, &spec);
            if !invalid.is_empty() {
                let examples: Vec<String> = invalid
                    .iter()
                    .take(3)
                    .map(|s| s.chars().take(55).collect())
                    .collect();
                return self.fail(
                    &format!(
                        "{} {}   {}",
                        t("incompatible"),
                        invalid.len(),
                        examples.join(" / ")
                    ),
                    cx,
                );
            }
        }
        self.run(Operation::Field(draft.previous.clone(), spec), cx);
    }

    pub(super) fn definition(&self, draft: &Definition, cx: &Context<Self>) -> Div {
        v_flex()
            .gap_3()
            .child(heading(t("field-settings")))
            .child(self.input(0, "field-name"))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_1()
                    .children(KINDS.map(|(kind, key)| {
                        button(key, t(key), cx, move |d, _, cx| {
                            if let Mode::Definition(editor) = &mut d.mode {
                                editor.kind = kind;
                                cx.notify();
                            }
                        })
                        .when(kind == draft.kind, |b| b.primary())
                    })),
            )
            .child(
                h_flex()
                    .gap_3()
                    .child(self.input(1, "units").flex_1())
                    .child(self.input(4, "position").flex_1()),
            )
            .when(
                matches!(draft.kind, FieldKind::Single | FieldKind::Multiple),
                |v| v.child(self.input(2, "choices")),
            )
            .child(self.input(3, "description"))
            .child(h_flex().child(button(
                "hide",
                t(if draft.hidden { "hidden" } else { "shown" }),
                cx,
                |d, _, cx| {
                    if let Mode::Definition(editor) = &mut d.mode {
                        editor.hidden = !editor.hidden;
                        cx.notify();
                    }
                },
            )))
            .child(muted(t("conversion")))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        button("save-field", t("save"), cx, |d, _, cx| {
                            d.save_definition(cx)
                        })
                        .primary(),
                    )
                    .child(back(cx)),
            )
    }

    pub(super) fn edit_cell(&mut self, mut edit: Edit, w: &mut Window, cx: &mut Context<Self>) {
        let raw = match &edit.previous.value {
            Cell::Value(s) => s.clone(),
            _ => String::new(),
        };
        if edit.field.spec.kind == FieldKind::Reference {
            let Some(book) = &self.data.book else {
                return self.fail(t("stale"), cx);
            };
            edit.targets = book
                .rows
                .iter()
                .map(|row| row.latest.report)
                .filter(|report| *report != edit.event.report)
                .collect();
            self.form(Mode::Value(Box::new(edit)), &[&raw, ""], w, cx);
        } else {
            self.form(Mode::Value(Box::new(edit)), &[&raw], w, cx);
        }
    }

    fn find_targets(&mut self, cx: &mut Context<Self>) {
        let Mode::Value(edit) = &self.mode else {
            return;
        };
        if self.chosen_ids(cx).is_none() {
            return self.fail(t("library-changed"), cx);
        }
        let event = edit.event.clone();
        let query = self.value(1, cx);
        let path = self.path.clone();
        self.busy = true;
        self.error.clear();
        let task = cx.background_spawn(async move {
            let result = crate::services::research::reference_targets(&path, &event, &query);
            (event, query, result)
        });
        cx.spawn(async move |view, cx| {
            let (event, query, result) = task.await;
            let _ = view.update(cx, |d, cx| {
                d.busy = false;
                if let Mode::Value(edit) = &mut d.mode
                    && edit.event == event
                {
                    match result {
                        Ok(targets) => {
                            edit.targets = targets;
                            edit.page = 0;
                            edit.query = query;
                        }
                        Err(reason) => d.error = data::explain(reason),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn target_picker(&self, edit: &Edit, book: &Book, cx: &Context<Self>) -> Div {
        const LIMIT: usize = 20;
        let total = edit.targets.len();
        let pages = total.div_ceil(LIMIT);
        let goto = |page| {
            move |d: &mut Desk, _: &mut Window, cx: &mut Context<Desk>| {
                if let Mode::Value(edit) = &mut d.mode {
                    edit.page = page;
                    cx.notify();
                }
            }
        };
        let mut area = v_flex().gap_2().child(self.input(1, "ref-search")).child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(button("find-ref", t("find-now"), cx, |d, _, cx| {
                    d.find_targets(cx)
                }))
                .child(
                    button("ref-prev", t("prev"), cx, goto(edit.page.saturating_sub(1)))
                        .disabled(edit.page == 0),
                )
                .child(muted(if total == 0 {
                    t("not-found").to_owned()
                } else {
                    format!("{} / {pages}  ({total})", edit.page + 1)
                }))
                .child(
                    button("ref-next", t("next"), cx, goto(edit.page + 1))
                        .disabled(edit.page + 1 >= pages),
                ),
        );
        if !edit.query.is_empty() {
            area = area.child(muted(format!("{}   {}", t("find-text"), edit.query)));
        }
        for (i, id) in edit
            .targets
            .iter()
            .enumerate()
            .skip(edit.page * LIMIT)
            .take(LIMIT)
        {
            let Ok(at) = book.rows.binary_search_by_key(id, |r| r.latest.report) else {
                area = area.child(muted(t("stale")));
                continue;
            };
            let row = &book.rows[at];
            let citation = id.citation_id();
            let label = format!("{}   {}", row.title, citation);
            area = area.child(
                button(("ref", i), label, cx, move |d, w, cx| {
                    d.inputs[0].update(cx, |input, cx| input.set_value(citation.clone(), w, cx));
                    cx.notify();
                })
                .ghost()
                .justify_start(),
            );
        }
        area
    }

    fn commit_cell(&mut self, value: Cell, w: &mut Window, cx: &mut Context<Self>) {
        let Mode::Value(edit) = &self.mode else {
            return;
        };
        if !edit.field.spec.accepts(&value) {
            return self.fail(t("invalid"), cx);
        }
        self.review_cell(edit.request(), value, w, cx, |d, edit, value, _, cx| {
            d.run(Operation::Cell(edit, value, None), cx);
        });
    }

    // Keep the original input and observed revision until the user authorizes
    // this exact change. The writer still checks the revision in its transaction.
    pub(super) fn review_cell(
        &mut self,
        edit: Box<data::CellEdit>,
        value: Cell,
        window: &mut Window,
        cx: &mut Context<Self>,
        save: impl FnOnce(&mut Self, Box<data::CellEdit>, Cell, &mut Window, &mut Context<Self>)
        + 'static,
    ) {
        if self.chosen_ids(cx).is_none() {
            return self.fail(t("library-changed"), cx);
        }
        if edit.previous.value == value || edit.previous.value == Cell::Empty {
            save(self, edit, value, window, cx);
            return;
        }
        let path = self.path.clone();
        self.busy = true;
        self.error.clear();
        let task = cx.background_spawn(async move {
            let pages = crate::services::research::replacement_pages(&path, &edit);
            (pages, edit)
        });
        cx.spawn_in(window, async move |view, cx| {
            let (pages, edit) = task.await;
            let accepted = match pages {
                Ok(pages) if pages.is_empty() => true,
                Ok(pages) => {
                    let message = replacement_message(&edit, &value, &pages);
                    let Ok(answer) = view.update_in(cx, |_, w, cx| {
                        w.prompt(
                            gpui::PromptLevel::Warning,
                            t("replace"),
                            Some(&message),
                            &[
                                gpui::PromptButton::cancel(t("cancel")),
                                gpui::PromptButton::new(t("replace-confirm")),
                            ],
                            cx,
                        )
                    }) else {
                        return;
                    };
                    matches!(answer.await, Ok(1))
                }
                Err(error) => {
                    let _ = view.update(cx, |d, cx| {
                        d.busy = false;
                        d.fail(&data::explain(error), cx);
                    });
                    return;
                }
            };
            let _ = view.update_in(cx, |d, w, cx| {
                d.busy = false;
                if accepted {
                    if d.chosen_ids(cx).is_none() {
                        return d.fail(t("library-changed"), cx);
                    }
                    save(d, edit, value, w, cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub(super) fn value_form(&self, edit: &Edit, cx: &Context<Self>) -> Div {
        let spec = &edit.field.spec;
        let current = match &edit.previous.value {
            Cell::Empty => t("empty"),
            Cell::Missing => t("missing"),
            Cell::NotApplicable => t("na"),
            Cell::Value(s) => s,
        };
        let mut area = v_flex()
            .gap_3()
            .child(heading(edit.title.clone()))
            .child(muted(format!(
                "{}   {}   {}",
                spec.name,
                kind_label(spec.kind),
                spec.unit
            )))
            .child(spec.description.clone())
            .child(muted(format!("{}   {current}", t("current"))))
            .child(self.input(
                0,
                match spec.kind {
                    FieldKind::Date => "date-hint",
                    FieldKind::Reference => "ref-hint",
                    FieldKind::Url => "url-hint",
                    FieldKind::Multiple => "multi-hint",
                    _ => "value",
                },
            ));
        let choices = if spec.kind == FieldKind::Check {
            vec!["true".into(), "false".into()]
        } else {
            spec.choices.clone()
        };
        let multiple = spec.kind == FieldKind::Multiple;
        let check = spec.kind == FieldKind::Check;
        area = area.child(h_flex().flex_wrap().gap_2().children(
            choices.into_iter().enumerate().map(|(i, s)| {
                let title = if check {
                    t(if s == "true" { "yes" } else { "no" }).to_owned()
                } else {
                    s.clone()
                };
                button(("choice", i), title, cx, move |d, w, cx| {
                    let text = if multiple {
                        toggle(&d.value(0, cx), &s)
                    } else {
                        s.clone()
                    };
                    d.inputs[0].update(cx, |input, cx| input.set_value(text, w, cx));
                    cx.notify();
                })
            }),
        ));
        area = area.child(
            h_flex()
                .gap_2()
                .flex_wrap()
                .child(
                    button("save-cell", t("save"), cx, |d, w, cx| {
                        d.commit_cell(Cell::Value(d.value(0, cx)), w, cx)
                    })
                    .primary(),
                )
                .children(
                    [
                        ("missing", Cell::Missing),
                        ("na", Cell::NotApplicable),
                        ("clear", Cell::Empty),
                    ]
                    .map(|(key, value)| {
                        button(key, t(key), cx, move |d, w, cx| {
                            d.commit_cell(value.clone(), w, cx)
                        })
                    }),
                )
                .child(back(cx)),
        );
        area = area
            .child(
                h_flex().child(button("open-source", t("open-source"), cx, |d, w, cx| {
                    d.open_cell_source(w, cx)
                })),
            )
            .child(muted(t("replace")));
        if spec.kind == FieldKind::Reference
            && let Some(book) = &self.data.book
        {
            area = area.child(self.target_picker(edit, book, cx));
        }
        area
    }
}

fn replacement_message(edit: &data::CellEdit, value: &Cell, pages: &[(String, u32)]) -> String {
    fn label(value: &Cell) -> &str {
        match value {
            Cell::Empty => t("empty"),
            Cell::Missing => t("missing"),
            Cell::NotApplicable => t("na"),
            Cell::Value(raw) => raw,
        }
    }
    let mut message = format!(
        "{}   {}\n{}  ->  {}",
        t("replace-count"),
        pages.len(),
        label(&edit.previous.value),
        label(value)
    );
    for (name, page) in pages.iter().take(8) {
        message.push_str(&format!("\n{name} p.{page}"));
    }
    if pages.len() > 8 {
        message.push_str(" ...");
    }
    message
}
