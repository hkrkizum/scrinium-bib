use super::*;
use crate::ui::layout::Layout;
use reference_application::SortColumn::{Doi, Lead, Title, Year};
use reference_application::SortDirection::{Ascending, Descending};

#[test]
fn crowded_headers_keep_a_label_and_long_tooltips_break_across_lines() -> Result<(), &'static str> {
    let sorted = SearchSort::from_rules(&SortColumn::ALL.map(|col| (col, Ascending)))
        .ok_or("invalid sort")?;
    assert_ne!(header_name("year", 54, true), label("year"));
    assert_eq!(header_name("year", 54, false), label("year"));
    assert_eq!(header_name("year", 160, true), label("year"));
    let text = tooltip(sorted);
    assert!(text.lines().count() > 1);
    assert!(
        SortColumn::ALL
            .iter()
            .all(|col| text.contains(label(col.field())))
    );
    Ok(())
}

#[test]
fn shift_click_adds_or_reverses_at_the_same_priority() {
    let first = SearchSort::Registration.toggle(Year);
    let next = extend(first, Lead);
    assert_eq!(next.rules(), [(Year, Descending), (Lead, Ascending)]);
    let title = extend(next, Title);
    assert_eq!(
        extend(title, Lead).rules(),
        [(Year, Descending), (Lead, Descending), (Title, Ascending)]
    );
    assert_eq!(title.toggle(Lead).rules(), [(Lead, Ascending)]);
    assert_eq!(extend(SearchSort::Registration, Year), first);
    assert_eq!(extend(title, Year).heading(), Some((Year, Ascending)));
    assert!(caption(title).contains(label(Title.field())));
    assert!(accessible(title).contains(label(Lead.field())));
    assert_eq!(marker(title, Lead), Some("2\u{2191}".to_owned()));
    assert_eq!(marker(title, Doi), None);
}

#[test]
fn reorder_replace_and_remove_are_bounded_and_no_duplicate_column_is_possible() {
    let pair = extend(SearchSort::Registration.toggle(Year), Title);
    let top = edit(pair, Title, Edit::Up);
    assert_eq!(top.rules(), [(Title, Ascending), (Year, Descending)]);
    assert_eq!(edit(top, Title, Edit::Up), top);
    assert_eq!(edit(top, Year, Edit::Down), top);
    assert_eq!(edit(top, Title, Edit::Down), pair);
    assert_eq!(edit(top, Year, Edit::Replace(Title)), top);
    let replaced = edit(top, Year, Edit::Replace(Doi));
    assert_eq!(replaced.rules(), [(Title, Ascending), (Doi, Descending)]);
    let one = edit(replaced, Title, Edit::Remove);
    assert_eq!(one, SearchSort::Column(Doi, Descending));
    assert_eq!(edit(one, Doi, Edit::Remove), SearchSort::Registration);
    assert_eq!(edit(one, Year, Edit::Remove), one);
    assert_eq!(
        edit(one, Lead, Edit::Set(Descending)).rules(),
        [(Doi, Descending), (Lead, Descending)]
    );
    assert_eq!(
        edit(top, Year, Edit::Set(Ascending)).rules(),
        [(Title, Ascending), (Year, Ascending)]
    );
}
#[test]
fn click_changes_direction_and_every_header_including_hidden_has_an_order() {
    let fields = Layout::default_columns()
        .map(|column| column.name)
        .collect::<Vec<_>>();
    assert_eq!(fields, SortColumn::ALL.map(SortColumn::field));
    for column in SortColumn::ALL {
        let first = SearchSort::Registration.toggle(column);
        let second = first.toggle(column);
        assert_eq!(second.toggle(column), first);
        assert_ne!(caption(first), caption(second));
        assert_ne!(accessible(first), accessible(second));
        let expected = if matches!(column, SortColumn::Year | SortColumn::Pdf) {
            SortDirection::Descending
        } else {
            SortDirection::Ascending
        };
        assert_eq!(first.heading(), Some((column, expected)));
    }
}
