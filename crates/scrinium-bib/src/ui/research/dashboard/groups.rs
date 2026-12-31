//! Group actual visible observations with the same equality and number
//! ordering as Matrix and Board. Keep the view's order inside each bucket.

use reference_domain::{
    research::{ReportId, ResearchRow},
    worksheet::{Cells, Column, Field, ViewKind, ViewSpec},
};
use std::collections::BTreeMap;

pub(super) fn groups(
    rows: &[ResearchRow],
    fields: &[Field],
    cells: &Cells,
    column: Column,
) -> Vec<Vec<usize>> {
    let positions: BTreeMap<ReportId, usize> = rows
        .iter()
        .enumerate()
        .map(|(i, r)| (r.latest.report, i))
        .collect();
    let mut ordered = rows.to_vec();
    let mut layout = ViewSpec::new("", ViewKind::Dashboard);
    layout.group = Some(column);
    layout.apply(&mut ordered, fields, cells);
    ordered
        .chunk_by(|a, b| column.same_group(a, b, fields, cells))
        .map(|group| {
            let mut positions: Vec<_> = group
                .iter()
                .map(|row| positions[&row.latest.report])
                .collect();
            positions.sort_unstable();
            positions
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use reference_domain::{
        ReferenceId,
        research::{ProjectId, ResearchAction, ResearchEvent},
        worksheet::{Cell, FieldId, FieldKind, FieldSpec},
    };

    fn row(i: u8) -> ResearchRow {
        ResearchRow {
            latest: ResearchEvent {
                project: ProjectId([8; 16]),
                report: ReportId([i; 16]),
                action: ResearchAction::Joined,
                recorded_at: 1,
                revision: 1,
            },
            work: ReferenceId(i.into()),
            title: format!("Paper {i}"),
            year: Some(2000 + i32::from(i % 2)),
        }
    }

    #[test]
    fn covers_filtered_rows_beyond_page_one_in_view_order() {
        let rows: Vec<_> = (0..99).rev().map(row).collect();
        let years = groups(&rows, &[], &Cells::new(), Column::Year);
        assert_eq!(years.len(), 2);
        assert_eq!(years[0].len(), 50);
        assert_eq!(years[0][0], 0);
        assert_eq!(years[0][49], 98);
        assert_eq!(years[1].len(), 49);
        assert_eq!(
            groups(&rows[80..83], &[], &Cells::new(), Column::Decision),
            [vec![0, 1, 2]]
        );
    }

    #[test]
    fn numeric_equivalence_does_not_absorb_missing_na_or_unset() {
        let rows: Vec<_> = (0..7).map(row).collect();
        let id = FieldId(80);
        let f = Field {
            project: ProjectId([8; 16]),
            id,
            spec: FieldSpec::new("N", FieldKind::Number),
            revision: 1,
        };
        let mut cells = Cells::new();
        for (i, value) in [
            Cell::Missing,
            Cell::Value("0".into()),
            Cell::NotApplicable,
            Cell::Value("0.0".into()),
            Cell::Value("10".into()),
            Cell::Value("7".into()),
        ]
        .into_iter()
        .enumerate()
        {
            cells.insert((rows[i].latest.report, id), value);
        }
        assert_eq!(
            groups(&rows, &[f], &cells, Column::Field(id)),
            [vec![1, 3], vec![5], vec![4], vec![0], vec![2], vec![6]]
        );
    }
}
