//! All edits preserve unrelated priorities and the direction of each rule.
use super::{SearchSort, SortColumn, SortDirection, arrow};

#[derive(Clone, Copy)]
pub(super) enum Edit {
    Up,
    Down,
    Remove,
    Set(SortDirection),
    Replace(SortColumn),
}

pub(super) fn edit(sort: SearchSort, column: SortColumn, change: Edit) -> SearchSort {
    let mut rules = sort.rules();
    let pos = rules.iter().position(|r| r.0 == column);
    match (pos, change) {
        (Some(i), Edit::Up) if i > 0 => rules.swap(i - 1, i),
        (Some(i), Edit::Down) if i + 1 < rules.len() => rules.swap(i, i + 1),
        (Some(i), Edit::Remove) => {
            rules.remove(i);
        }
        (Some(i), Edit::Replace(next)) => rules[i].0 = next,
        (Some(i), Edit::Set(direction)) => rules[i].1 = direction,
        (None, Edit::Set(direction)) => rules.push((column, direction)),
        _ => return sort,
    }
    SearchSort::from_rules(&rules).unwrap_or(sort)
}

pub(in crate::view) fn extend(sort: SearchSort, column: SortColumn) -> SearchSort {
    let direction = sort
        .rules()
        .into_iter()
        .find(|r| r.0 == column)
        .map(|(_, dir)| dir.reversed())
        .or_else(|| {
            SearchSort::Registration
                .toggle(column)
                .heading()
                .map(|r| r.1)
        });
    direction.map_or(sort, |dir| edit(sort, column, Edit::Set(dir)))
}

pub(in crate::view) fn marker(sort: SearchSort, column: SortColumn) -> Option<String> {
    let rules = sort.rules();
    let i = rules.iter().position(|r| r.0 == column)?;
    let arrow = arrow(rules[i].1);
    Some(if rules.len() == 1 {
        arrow.into()
    } else {
        format!("{}{arrow}", i + 1)
    })
}
