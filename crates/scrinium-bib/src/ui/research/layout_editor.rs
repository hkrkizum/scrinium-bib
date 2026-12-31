use super::*;
use reference_domain::worksheet::{CellState, Condition};

#[derive(Clone, Copy)]
pub(super) enum Change {
    Earlier,
    Later,
    Wider,
    Narrower,
    Visible,
    Sort,
    Group,
    Filter { checkbox: bool },
}

fn next_condition(current: Option<Condition>, column: Column, checkbox: bool) -> Option<Condition> {
    let current = current.filter(|c| c.column() == column);
    match column {
        Column::Decision => match current {
            None => Some(Condition::Unreviewed),
            Some(Condition::Unreviewed) => Some(Condition::Decision(Decision::Include)),
            Some(Condition::Decision(Decision::Include)) => {
                Some(Condition::Decision(Decision::Exclude))
            }
            Some(Condition::Decision(Decision::Exclude)) => {
                Some(Condition::Decision(Decision::Hold))
            }
            _ => None,
        },
        Column::Field(id) => {
            let next = match current {
                None => CellState::Empty,
                Some(Condition::Cell(_, CellState::Empty)) => CellState::Missing,
                Some(Condition::Cell(_, CellState::Missing)) => CellState::NotApplicable,
                Some(Condition::Cell(_, CellState::NotApplicable)) if checkbox => {
                    CellState::Check(true)
                }
                Some(Condition::Cell(_, CellState::Check(true))) => CellState::Check(false),
                _ => return None,
            };
            Some(Condition::Cell(id, next))
        }
        _ => None,
    }
}

pub(super) fn change(spec: &mut ViewSpec, column: Column, action: Change) {
    let pos = spec.columns.iter().position(|&(c, _)| c == column);
    match action {
        Change::Filter { checkbox } => {
            spec.condition = next_condition(spec.condition, column, checkbox);
        }
        Change::Sort => match spec.sort.iter().position(|&(c, _)| c == column) {
            None => spec.sort.push((column, false)),
            Some(i) if !spec.sort[i].1 => spec.sort[i].1 = true,
            Some(i) => {
                spec.sort.remove(i);
            }
        },
        Change::Group => {
            spec.group = if spec.group == Some(column) {
                None
            } else {
                Some(column)
            }
        }
        Change::Visible if column != Column::Title => {
            if let Some(i) = pos {
                spec.columns.remove(i);
                spec.condition = spec.condition.filter(|c| c.column() != column);
                spec.sort.retain(|&(c, _)| c != column);
                if spec.group == Some(column) {
                    spec.group = None;
                }
            } else {
                spec.columns.push((column, 174));
            }
        }
        _ => {
            if let Some(i) = pos {
                match action {
                    Change::Earlier if i > 0 => spec.columns.swap(i, i - 1),
                    Change::Later if i + 1 < spec.columns.len() => spec.columns.swap(i, i + 1),
                    Change::Wider => spec.columns[i].1 = (spec.columns[i].1 + 20).min(2000),
                    Change::Narrower => {
                        spec.columns[i].1 = spec.columns[i].1.saturating_sub(20).max(40)
                    }
                    _ => (),
                }
            }
        }
    }
}

pub(super) struct Layout {
    previous: Option<View>,
    draft: ViewSpec,
}

fn adjust(
    key: &'static str,
    index: usize,
    text: impl Into<SharedString>,
    action: Change,
    col: Column,
    cx: &Context<Desk>,
) -> Button {
    button((key, index), text, cx, move |d, _, cx| {
        if let Mode::Layout(editor) = &mut d.mode {
            change(&mut editor.draft, col, action);
            cx.notify();
        }
    })
}

impl Desk {
    pub(super) fn edit_layout(
        &mut self,
        previous: Option<View>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let draft = previous
            .as_ref()
            .map(|v| v.spec.clone())
            .unwrap_or_else(|| {
                let kind = self.presentation();
                if explore::VIEWS.iter().any(|&(k, _)| k == kind) {
                    return explore::draft_analysis(self.active_view().map(|v| &v.spec), kind);
                }
                let mut spec = ViewSpec::new("", ViewKind::Table);
                if let Some(book) = &self.data.book {
                    spec.columns.extend(
                        book.fields
                            .iter()
                            .filter(|f| !f.spec.hidden)
                            .map(|f| (Column::Field(f.id), 174)),
                    );
                }
                spec
            });
        let name = draft.name.clone();
        let filter = draft.filter.clone();
        self.form(
            Mode::Layout(Box::new(Layout { previous, draft })),
            &[&name, &filter],
            w,
            cx,
        );
    }

    fn save_layout(&mut self, cx: &mut Context<Self>) {
        let Mode::Layout(editor) = &self.mode else {
            return;
        };
        let mut spec = editor.draft.clone();
        spec.name = self.value(0, cx);
        spec.filter = self.value(1, cx);
        if spec.kind == ViewKind::Board && spec.group.is_none() {
            spec.group = Some(Column::Decision);
        }
        self.run(Operation::SaveView(editor.previous.clone(), spec), cx);
    }

    pub(super) fn layout_editor(&self, editor: &Layout, cx: &Context<Self>) -> Div {
        let Some(book) = &self.data.book else {
            return div();
        };
        let spec = &editor.draft;
        let mut bar = h_flex().gap_2().flex_wrap();
        for (kind, id) in [
            (ViewKind::Table, "table"),
            (ViewKind::Board, "board"),
            (ViewKind::Matrix, "matrix"),
            (ViewKind::Dashboard, "dashboard"),
        ]
        .into_iter()
        .chain(explore::VIEWS)
        {
            bar = bar.child(
                button(id, t(id), cx, move |d, _, cx| {
                    if let Mode::Layout(editor) = &mut d.mode {
                        editor.draft.kind = kind;
                        if kind == ViewKind::Board {
                            editor.draft.group.get_or_insert(Column::Decision);
                        }
                        cx.notify();
                    }
                })
                .when(spec.kind == kind, |b| b.primary()),
            );
        }
        let mut actions = h_flex()
            .gap_2()
            .child(button("save", t("save"), cx, |d, _, cx| d.save_layout(cx)).primary())
            .child(back(cx));
        if let Some(previous) = &editor.previous {
            let view = previous.clone();
            actions = actions.child(
                button("delete", t("delete-view"), cx, move |d, w, cx| {
                    d.form(Mode::DeleteView(Box::new(view.clone())), &[], w, cx)
                })
                .ghost(),
            );
        }
        let mut panel = v_flex()
            .gap_2()
            .child(heading(t("layout")))
            .child(bar)
            .child(
                h_flex()
                    .gap_2()
                    .child(self.input(0, "view-name").flex_1())
                    .child(self.input(1, "filter").flex_1()),
            )
            .child(actions)
            .child(muted(t("filter-hint")))
            .child(muted(t(if spec.kind == ViewKind::Dashboard {
                "dash-arrange"
            } else {
                "arrange-hint"
            })));
        let columns = spec.columns.iter().map(|&(c, _)| c).chain(
            [Column::Year, Column::Decision]
                .into_iter()
                .chain(book.fields.iter().map(|f| Column::Field(f.id)))
                .filter(|c| !spec.columns.iter().any(|(k, _)| k == c)),
        );
        for (i, col) in columns.enumerate() {
            let width = spec
                .columns
                .iter()
                .find(|&&(c, _)| c == col)
                .map(|&(_, w)| w);
            let sort = spec
                .sort
                .iter()
                .enumerate()
                .find(|(_, v)| v.0 == col)
                .map(|(n, (_, desc))| {
                    format!("{} {}", n + 1, t(if *desc { "desc" } else { "asc" }))
                })
                .unwrap_or_else(|| t("sort").into());
            let mut line = h_flex()
                .gap_1()
                .w_full()
                .border_b_1()
                .border_color(rgb(LINE))
                .py_1()
                .child(
                    div()
                        .min_w(px(128.))
                        .flex_1()
                        .truncate()
                        .child(book.label(col)),
                )
                .child(
                    adjust(
                        "visibility",
                        i,
                        t(if width.is_some() { "display" } else { "hide" }),
                        Change::Visible,
                        col,
                        cx,
                    )
                    .disabled(col == Column::Title),
                );
            if let Some(w) = width {
                line = line
                    .child(adjust("earlier", i, t("up"), Change::Earlier, col, cx).disabled(i == 0))
                    .child(
                        adjust("later", i, t("down"), Change::Later, col, cx)
                            .disabled(i + 1 == spec.columns.len()),
                    )
                    .when(spec.kind != ViewKind::Dashboard, |line| {
                        line.child(adjust("narrow", i, "-", Change::Narrower, col, cx))
                            .child(div().w(px(57.)).child(format!("{w} px")))
                            .child(adjust("wide", i, "+", Change::Wider, col, cx))
                    })
                    .child(adjust("sort", i, sort, Change::Sort, col, cx))
                    .child(
                        adjust("group", i, t("group"), Change::Group, col, cx)
                            .when(spec.group == Some(col), |b| b.primary()),
                    );
                if matches!(col, Column::Decision | Column::Field(_)) {
                    let selected = spec.condition.filter(|c| c.column() == col);
                    let label = selected.map_or_else(|| t("filter-state"), Book::condition_label);
                    let checkbox = matches!(col, Column::Field(id) if book.field(id).is_some_and(|f| f.spec.kind == FieldKind::Check));
                    line = line.child(
                        adjust(
                            "filter-state",
                            i,
                            label,
                            Change::Filter { checkbox },
                            col,
                            cx,
                        )
                        .when(selected.is_some(), |b| b.primary()),
                    );
                }
            }
            panel = panel.child(line);
        }
        panel
    }
}
