//! Stable library sort identities, independent of localized headings.

/// A direction applies to present values only. Missing values always come last.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SortDirection {
    /// Smallest first.
    Ascending,
    /// Largest first.
    Descending,
}

impl SortDirection {
    /// Toggle the direction of an already selected heading.
    pub fn reversed(self) -> Self {
        match self {
            Self::Ascending => Self::Descending,
            Self::Descending => Self::Ascending,
        }
    }
}

macro_rules! columns {
    ($($variant:ident => $field:literal, $doc:literal;)+) => {
        /// Columns shared by the grid, saved views and ordered batch exports.
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum SortColumn {
            $(#[doc = $doc] $variant,)+
        }

        impl SortColumn {
            /// All columns in default layout order.
            pub const ALL: [Self; 13] = [$(Self::$variant,)+];

            /// Stable layout identifier.
            pub const fn field(self) -> &'static str {
                match self { $(Self::$variant => $field,)+ }
            }

            /// Resolve a layout identifier without accepting arbitrary SQL names.
            pub fn from_field(field: &str) -> Option<Self> {
                match field { $($field => Some(Self::$variant),)+ _ => None }
            }
        }
    };
}

columns! {
    Pdf => "pdf", "Representative attachment status.";
    Year => "year", "Publication year.";
    Lead => "lead", "First author or organization.";
    Title => "title", "Normalized title.";
    Publication => "publication", "Normalized journal or container title.";
    Type => "type", "Localized reference type.";
    Volume => "volume", "Volume in natural order.";
    Issue => "issue", "Issue in natural order.";
    Pages => "pages", "Page range in natural order.";
    Tag => "tag", "Names of tags, excluding collections.";
    Key => "key", "Citation key.";
    Doi => "DOI", "Original DOI.";
    Pmid => "PMID", "PubMed identifier in natural order.";
}

/// Validated, priority-ordered rules. Only `SearchSort::from_rules` creates
/// this representation so no column can occur twice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SortRules([Option<(SortColumn, SortDirection)>; SortColumn::ALL.len()]);

impl SearchSort {
    /// Build an ordering from highest to lowest priority. No rules restores
    /// registration order, and repeated columns are invalid in either direction.
    pub fn from_rules(rules: &[(SortColumn, SortDirection)]) -> Option<Self> {
        match rules {
            [] => Some(Self::Registration),
            &[(column, direction)] => Some(Self::Column(column, direction)),
            _ if rules.len() > SortColumn::ALL.len() => None,
            _ => {
                let mut slots = SortRules([None; SortColumn::ALL.len()]);
                for (index, &rule) in rules.iter().enumerate() {
                    if rules[..index].iter().any(|other| other.0 == rule.0) {
                        return None;
                    }
                    slots.0[index] = Some(rule);
                }
                Some(Self::Multiple(slots))
            }
        }
    }

    /// List editable headings in priority order. A legacy order maps to its
    /// visible heading when the user edits the list of rules.
    pub fn rules(self) -> Vec<(SortColumn, SortDirection)> {
        match self {
            Self::Multiple(rules) => rules.0.into_iter().flatten().collect(),
            _ => self.heading().into_iter().collect(),
        }
    }

    /// Identify the visible heading and direction, including legacy preferences.
    pub fn heading(self) -> Option<(SortColumn, SortDirection)> {
        match self {
            Self::Registration => None,
            Self::Title => Some((SortColumn::Title, SortDirection::Ascending)),
            Self::YearDescending => Some((SortColumn::Year, SortDirection::Descending)),
            Self::Column(column, direction) => Some((column, direction)),
            Self::Multiple(rules) => rules.0[0],
        }
    }

    /// A second click reverses a heading. New year and PDF clicks prioritize
    /// recent publications and main PDFs respectively.
    pub fn toggle(self, column: SortColumn) -> Self {
        let direction = match self.heading() {
            Some((active, direction)) if active == column => direction.reversed(),
            _ if matches!(column, SortColumn::Year | SortColumn::Pdf) => SortDirection::Descending,
            _ => SortDirection::Ascending,
        };
        Self::Column(column, direction)
    }
}

/// Ordering of works, with ties resolved by ascending library ID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchSort {
    /// Oldest registration first.
    Registration,
    /// Legacy original titles in ascending binary order.
    Title,
    /// Legacy newest publication first, with unknown years last.
    YearDescending,
    /// A standard heading in either direction.
    Column(SortColumn, SortDirection),
    /// Two or more distinct columns with independent directions.
    Multiple(SortRules),
}

#[cfg(test)]
mod tests {
    use super::{
        SearchSort,
        SortColumn::{self, *},
        SortDirection::*,
    };

    #[test]
    fn combined_rules_keep_priority_and_reject_repeated_columns() -> Result<(), &'static str> {
        assert_eq!(SearchSort::from_rules(&[]), Some(SearchSort::Registration));
        assert!(SearchSort::Registration.rules().is_empty());
        assert_eq!(SearchSort::YearDescending.rules(), [(Year, Descending)]);
        assert_eq!(SearchSort::Title.rules(), [(Title, Ascending)]);
        let rules = SortColumn::ALL.map(|column| (column, Ascending));
        assert_eq!(
            SearchSort::from_rules(&rules[..1]),
            Some(SearchSort::Column(Pdf, Ascending))
        );
        let combined = SearchSort::from_rules(&rules).ok_or("invalid order")?;
        assert_eq!(combined.rules(), rules);
        assert_eq!(combined.heading(), Some((Pdf, Ascending)));
        assert_eq!(combined.toggle(Pdf), SearchSort::Column(Pdf, Descending));
        assert_eq!(combined.toggle(Title), SearchSort::Column(Title, Ascending));
        assert!(
            SearchSort::from_rules(&[(Year, Descending), (Lead, Ascending), (Year, Ascending)])
                .is_none()
        );
        let mut too_many = rules.to_vec();
        too_many.push((Lead, Descending));
        assert!(SearchSort::from_rules(&too_many).is_none());
        Ok(())
    }
}
