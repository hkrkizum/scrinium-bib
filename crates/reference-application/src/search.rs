use reference_domain::Reference;

use crate::{Library, ReferenceStore};

/// Select works by one public field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchFilter<'a> {
    /// Literal substring of the title. An empty term clears the filter.
    TitleContains(&'a str),
    /// Exact, case-sensitive spelling of a citation key.
    CitationKey(&'a str),
}

/// Ordering of works, with ties resolved by ascending library ID.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchSort {
    /// Oldest registration first.
    Registration,
    /// Original titles in ascending binary order.
    Title,
    /// Newest publication first, with unknown years last.
    YearDescending,
}

/// A page requested for one committed input generation.
#[derive(Clone, Copy, Debug)]
pub struct SearchRequest<'a> {
    /// The field and term to match.
    pub filter: SearchFilter<'a>,
    /// Stable order before pagination.
    pub sort: SearchSort,
    /// Number of matching works to skip.
    pub offset: u32,
    /// Maximum number of works to return.
    pub limit: u32,
    /// Caller-assigned identifier of the committed search.
    pub generation: u64,
}

/// Search results from a single library snapshot.
#[derive(Debug, Eq, PartialEq)]
pub struct SearchPage {
    /// Generation copied from the request.
    pub generation: u64,
    /// Number of matches before applying the requested range.
    pub total: u64,
    /// Complete works in the requested range.
    pub records: Vec<Reference>,
}

/// The visible page for the latest committed request.
#[derive(Default)]
pub struct SearchResults {
    generation: Option<u64>,
    current: Option<SearchPage>,
}

impl SearchResults {
    /// Clear the old page before dispatch. Give each new request a fresh generation.
    pub fn begin(&mut self, request: &SearchRequest<'_>) {
        self.generation = Some(request.generation);
        self.current = None;
    }

    /// Discard a late response even if the current page has not arrived yet.
    pub fn accept(&mut self, page: SearchPage) {
        if self.generation == Some(page.generation) {
            self.current = Some(page);
        }
    }

    /// The latest matching page, if it has arrived.
    pub fn current(&self) -> Option<&SearchPage> {
        self.current.as_ref()
    }
}

/// Search capability of a library store.
pub trait ReferenceSearch: ReferenceStore {
    /// Count and page works using the same snapshot.
    fn search(&mut self, request: SearchRequest<'_>) -> Result<SearchPage, Self::Error>;

    /// Recreate the derived search data from the stored originals.
    fn rebuild_search_index(&mut self) -> Result<(), Self::Error>;
}

impl<S: ReferenceSearch> Library<S> {
    /// Search the library for one page of references.
    pub fn search(&mut self, request: SearchRequest<'_>) -> Result<SearchPage, S::Error> {
        self.0.search(request)
    }

    /// Rebuild the index without modifying bibliographic records.
    pub fn rebuild_search_index(&mut self) -> Result<(), S::Error> {
        self.0.rebuild_search_index()
    }
}
