use reference_domain::{Label, LabelId, Reference, ReferenceId};

use crate::{Library, ReferenceStore, TrashEntry};

/// Select works by one public field.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SearchFilter<'a> {
    /// Boolean expression with field-specific operands.
    Advanced(&'a str),
    /// Literal substring of the title. An empty term clears the filter.
    TitleContains(&'a str),
    /// Literal substring of a personal or organizational author.
    AuthorContains(&'a str),
    /// Literal substring of the journal or other containing publication.
    ContainerContains(&'a str),
    /// Entire publication year, excluding undated works.
    Year(&'a str),
    /// Whole DOI, also accepting the doi.org URL or DOI: prefix.
    Doi(&'a str),
    /// Whole PubMed identifier, preserving leading zeroes.
    Pmid(&'a str),
    /// Literal substring of the abstract.
    AbstractContains(&'a str),
    /// Literal substring of a tag name, excluding collections.
    TagContains(&'a str),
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

/// A filtered page and its classification data from the same read transaction.
#[derive(Debug, Eq, PartialEq)]
pub struct BrowsePage {
    /// Matching works after sorting and pagination.
    pub page: SearchPage,
    /// All available tags and collections, including empty ones.
    pub labels: Vec<Label>,
    /// Label links for the returned works only.
    pub memberships: Vec<(ReferenceId, LabelId)>,
    /// Current trash entries in page order. Empty for active works.
    pub trash_entries: Vec<TrashEntry>,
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
    /// Count and page active works using the same snapshot.
    fn search(&mut self, request: SearchRequest<'_>) -> Result<SearchPage, Self::Error>;

    /// Include the label catalog and optionally restrict matches to one label.
    fn browse(
        &mut self,
        request: SearchRequest<'_>,
        label: Option<LabelId>,
    ) -> Result<BrowsePage, Self::Error>;

    /// Search only works in the trash, including their current entry IDs.
    fn browse_trash(&mut self, request: SearchRequest<'_>) -> Result<BrowsePage, Self::Error>;

    /// Recreate the derived search data from the stored originals.
    fn rebuild_search_index(&mut self) -> Result<(), Self::Error>;
}

impl<S: ReferenceSearch> Library<S> {
    /// Search active works within a tag, a collection or the entire library.
    pub fn browse(
        &mut self,
        request: SearchRequest<'_>,
        label: Option<LabelId>,
    ) -> Result<BrowsePage, S::Error> {
        self.0.browse(request, label)
    }

    /// Browse the trash without mixing deleted works into active search results.
    pub fn browse_trash(&mut self, request: SearchRequest<'_>) -> Result<BrowsePage, S::Error> {
        self.0.browse_trash(request)
    }

    /// Search the library for one page of active references.
    pub fn search(&mut self, request: SearchRequest<'_>) -> Result<SearchPage, S::Error> {
        self.0.search(request)
    }

    /// Rebuild the index without modifying bibliographic records.
    pub fn rebuild_search_index(&mut self) -> Result<(), S::Error> {
        self.0.rebuild_search_index()
    }
}
