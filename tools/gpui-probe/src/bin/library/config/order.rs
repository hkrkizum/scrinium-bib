//! Keep both pre-column settings spellings. An unknown ID must stop a write
//! rather than silently turn a saved search into a different ordering.
use reference_application::{SearchSort, SortColumn, SortDirection};
use serde::{Deserialize, Deserializer, Serializer, de::Error};

pub(crate) fn code(sort: SearchSort) -> String {
    match sort {
        SearchSort::Registration => "registration".into(),
        SearchSort::Title => "title".into(),
        SearchSort::YearDescending => "year_descending".into(),
        SearchSort::Column(column, direction) => {
            let field = column.field().to_ascii_lowercase();
            let suffix = match direction {
                SortDirection::Ascending => "ascending",
                SortDirection::Descending => "descending",
            };
            format!("column_{field}_{suffix}")
        }
    }
}

pub(crate) fn parse(value: &str) -> Option<SearchSort> {
    match value {
        "registration" => Some(SearchSort::Registration),
        "title" => Some(SearchSort::Title),
        "year_descending" => Some(SearchSort::YearDescending),
        _ => {
            let (name, dir) = value.strip_prefix("column_")?.split_once('_')?;
            let column = SortColumn::ALL
                .into_iter()
                .find(|c| c.field().to_ascii_lowercase() == name)?;
            let direction = match dir {
                "ascending" => SortDirection::Ascending,
                "descending" => SortDirection::Descending,
                _ => return None,
            };
            Some(SearchSort::Column(column, direction))
        }
    }
}

pub(crate) fn startup(value: &str) -> Option<SearchSort> {
    match value {
        "year" => Some(SearchSort::YearDescending),
        "year_descending" => None,
        _ => parse(value),
    }
}

pub(crate) fn serialize<S: Serializer>(
    sort: &SearchSort,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(&code(*sort))
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<SearchSort, D::Error> {
    parse(&String::deserialize(deserializer)?).ok_or_else(|| D::Error::custom("invalid view order"))
}
