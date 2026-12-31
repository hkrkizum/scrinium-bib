//! Table and Matrix address the same cells. Board cards are grouped by the
//! same typed key that drives the saved sort, independent of the visible page.
use super::*;

impl Book {
    pub(super) fn grid(&self, rows: &[ResearchRow], spec: &ViewSpec, cx: &Context<Desk>) -> Div {
        let columns: Vec<_> = spec
            .columns
            .iter()
            .copied()
            .filter(|&(c, _)| self.shown(c))
            .collect();
        let group = spec.group.filter(|&g| self.shown(g));
        // GPUI computes the horizontal scroll extent from its direct child.
        // Descendant cells can overflow a stretched flex container invisibly.
        let mut grid = v_flex().flex_shrink_0();
        match spec.kind {
            ViewKind::Matrix => {
                let w = columns
                    .iter()
                    .find(|(c, _)| *c == Column::Title)
                    .map_or(240, |&(_, w)| w);
                grid = grid.w(px(190. + f32::from(w) * rows.len() as f32));
                for (j, &(col, _)) in columns.iter().enumerate() {
                    let mut line = h_flex().flex_shrink_0().child(header(self.label(col), 190));
                    for (i, row) in rows.iter().enumerate() {
                        line = line.child(self.datum(i * columns.len() + j, row, col, w, cx));
                    }
                    grid = grid.child(line);
                }
            }
            ViewKind::Board => {
                let group = group.unwrap_or(Column::Decision);
                let mut lanes = h_flex().items_start().gap_3();
                let mut i = 0;
                let mut width = 0.;
                for chunk in rows.chunk_by(|a, b| self.same_group(a, b, group)) {
                    width += 272. + if i == 0 { 0. } else { 12. };
                    let name = self.value(&chunk[0], group);
                    let mut lane = v_flex()
                        .w(px(272.))
                        .flex_shrink_0()
                        .gap_2()
                        .p_2()
                        .rounded_md()
                        .bg(rgb(HOVER))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(format!(
                            "{} ({})",
                            name,
                            chunk.len()
                        )));
                    for row in chunk {
                        let mut card = v_flex().bg(rgb(0xffffff)).rounded_md().overflow_hidden();
                        for (j, &(col, _)) in columns.iter().enumerate() {
                            if col == Column::Year && row.year.is_none() {
                                continue;
                            }
                            if let Column::Field(id) = col {
                                if !self.cells.contains_key(&(row.latest.report, id)) {
                                    continue;
                                }
                                card = card.child(muted(self.label(col)).px_2().pt_1());
                            }
                            card = card.child(self.datum(i * columns.len() + j, row, col, 256, cx));
                        }
                        lane = lane.child(card);
                        i += 1;
                    }
                    lanes = lanes.child(lane);
                }
                grid = grid.w(px(width)).child(lanes);
            }
            _ => {
                grid = grid.w(px(columns.iter().map(|(_, width)| f32::from(*width)).sum()));
                let mut line = h_flex().flex_shrink_0();
                for &(col, w) in &columns {
                    line = line.child(header(self.label(col), w));
                }
                grid = grid.child(line);
                for (i, row) in rows.iter().enumerate() {
                    if let Some(group) = group
                        && (i == 0 || !self.same_group(&rows[i - 1], row, group))
                    {
                        grid = grid.child(
                            muted(format!(
                                "{}   {}",
                                self.label(group),
                                self.value(row, group)
                            ))
                            .p_2(),
                        );
                    }
                    let mut line = h_flex().flex_shrink_0();
                    for (j, &(col, width)) in columns.iter().enumerate() {
                        line = line.child(self.datum(i * columns.len() + j, row, col, width, cx));
                    }
                    grid = grid.child(line);
                }
            }
        }
        grid
    }

    fn same_group(&self, a: &ResearchRow, b: &ResearchRow, col: Column) -> bool {
        col.same_group(a, b, &self.fields, &self.cells)
    }
}

fn header(label: String, width: u16) -> Div {
    div()
        .w(px(f32::from(width)))
        .h(px(36.))
        .px_2()
        .py_2()
        .flex_shrink_0()
        .truncate()
        .bg(rgb(TINT))
        .text_color(rgb(ACCENT))
        .border_r_1()
        .border_color(rgb(LINE))
        .font_weight(FontWeight::SEMIBOLD)
        .child(label)
}
