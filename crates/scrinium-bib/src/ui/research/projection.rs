//! Shared values and cell controls for tabular and gallery presentations.
use super::workspace::verdict;
use super::*;

pub(super) const PAGE: usize = 32;

impl Book {
    pub(super) fn condition_label(
        condition: reference_domain::worksheet::Condition,
    ) -> &'static str {
        use reference_domain::worksheet::{CellState, Condition};
        t(match condition {
            Condition::Unreviewed => "unreviewed",
            Condition::Decision(Decision::Include) => "include",
            Condition::Decision(Decision::Exclude) => "exclude",
            Condition::Decision(Decision::Hold) => "hold",
            Condition::Cell(_, CellState::Empty) => "empty",
            Condition::Cell(_, CellState::Missing) => "missing",
            Condition::Cell(_, CellState::NotApplicable) => "na",
            Condition::Cell(_, CellState::Check(true)) => "yes",
            Condition::Cell(_, CellState::Check(false)) => "no",
        })
    }

    pub(super) fn field(&self, id: FieldId) -> Option<&Field> {
        self.fields.iter().find(|f| f.id == id)
    }

    pub(super) fn shown(&self, col: Column) -> bool {
        match col {
            Column::Field(id) => self.field(id).is_some_and(|f| !f.spec.hidden),
            _ => true,
        }
    }

    pub(super) fn label(&self, col: Column) -> String {
        match col {
            Column::Title => t("paper-title").into(),
            Column::Year => t("year").into(),
            Column::Decision => t("decision").into(),
            Column::Field(id) => self
                .field(id)
                .map(|f| {
                    let s = &f.spec;
                    if s.unit.is_empty() {
                        s.name.clone()
                    } else {
                        format!("{} ({})", s.name, s.unit)
                    }
                })
                .unwrap_or_default(),
        }
    }

    pub(super) fn value(&self, row: &ResearchRow, col: Column) -> String {
        match col {
            Column::Decision => verdict(&row.latest.action).into(),
            Column::Field(id) => match self.cells.get(&(row.latest.report, id)) {
                None | Some(Cell::Empty) => t("empty").into(),
                Some(Cell::NotApplicable) => t("na").into(),
                Some(Cell::Missing) => t("missing").into(),
                Some(Cell::Value(raw))
                    if self
                        .field(id)
                        .is_some_and(|f| f.spec.kind == FieldKind::Check) =>
                {
                    t(if raw == "true" { "yes" } else { "no" }).into()
                }
                Some(Cell::Value(raw)) => raw.clone(),
            },
            _ => col.display(row, &self.cells),
        }
    }

    pub(super) fn datum(
        &self,
        index: usize,
        row: &ResearchRow,
        col: Column,
        width: u16,
        cx: &Context<Desk>,
    ) -> impl IntoElement + use<> {
        let value = self.value(row, col);
        let interactive = col != Column::Year;
        let item = row.clone();
        let key = match col {
            Column::Field(id) => Some(id),
            _ => None,
        };
        div()
            .id(("datum", index))
            .flex_shrink_0()
            .w(px(f32::from(width)))
            .h(px(36.))
            .px_2()
            .py_2()
            .border_b_1()
            .border_r_1()
            .border_color(rgb(LINE))
            .truncate()
            .when(col == Column::Decision, |d| {
                d.text_color(rgb(ACCENT)).font_weight(FontWeight::SEMIBOLD)
            })
            .when(
                key.is_some_and(|id| !self.cells.contains_key(&(row.latest.report, id))),
                |d| d.text_color(rgb(MUTED)),
            )
            .child(value)
            .when(interactive, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(rgb(TINT)))
                    .on_click(cx.listener(move |desk, _, window, cx| {
                        if let Some(id) = key {
                            let Some(book) = desk.data.book.as_ref() else {
                                return;
                            };
                            let Some(field) = book.field(id) else {
                                return;
                            };
                            let edit = Edit::new(&item, field, book);
                            desk.edit_cell(edit, window, cx);
                        } else {
                            desk.review(item.clone(), window, cx);
                        }
                    }))
            })
    }
}
