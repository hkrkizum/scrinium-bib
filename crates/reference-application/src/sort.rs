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

impl SearchSort {
    /// Identify the visible heading and direction, including legacy preferences.
    pub fn heading(self) -> Option<(SortColumn, SortDirection)> {
        match self {
            Self::Registration => None,
            Self::Title => Some((SortColumn::Title, SortDirection::Ascending)),
            Self::YearDescending => Some((SortColumn::Year, SortDirection::Descending)),
            Self::Column(column, direction) => Some((column, direction)),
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
}
