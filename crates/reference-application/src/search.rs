use reference_domain::{Label, LabelId, Reference, ReferenceId};

use crate::library::Library;
use crate::sort::SearchSort;
use reference_domain::TrashEntry;

/// Library scope before text filtering.
#[derive(Clone, Copy)]
pub enum ListScope {
    /// Active references, optionally restricted to a tag or collection.
    Active(Option<LabelId>),
    /// Trashed references.
    Trash,
}

/// Filter on registered PDF paths without accessing the file system.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PdfFilter {
    /// Ignore PDF associations.
    #[default]
    All,
    /// At least one managed copy or external link.
    With,
    /// No PDF path, including unresolved import references only.
    Without,
}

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
pub trait ReferenceSearch {
    /// Failure reported by this query adapter.
    type Error: std::error::Error + 'static;

    /// Count and page active works using the same snapshot.
    fn search(&mut self, request: SearchRequest<'_>) -> Result<SearchPage, Self::Error>;

    /// Apply the scope and PDF predicate before counting and paging.
    fn filtered_browse(
        &mut self,
        request: SearchRequest<'_>,
        scope: ListScope,
        pdf: PdfFilter,
    ) -> Result<BrowsePage, Self::Error>;

    /// Include the label catalog and optionally restrict matches to one label.
    fn browse(
        &mut self,
        request: SearchRequest<'_>,
        label: Option<LabelId>,
    ) -> Result<BrowsePage, Self::Error> {
        self.filtered_browse(request, ListScope::Active(label), PdfFilter::All)
    }

    /// Search only works in the trash, including their current entry IDs.
    fn browse_trash(&mut self, request: SearchRequest<'_>) -> Result<BrowsePage, Self::Error> {
        self.filtered_browse(request, ListScope::Trash, PdfFilter::All)
    }
}

/// Optional write capability for servicing a library's search index.
pub trait IndexMaintenance {
    /// Failure reported by the maintenance adapter.
    type Error: std::error::Error + 'static;

    /// Recreate the derived search data from the stored originals.
    fn rebuild_search_index(&mut self) -> Result<(), Self::Error>;
}

impl<S: ReferenceSearch> Library<S> {
    /// Return a consistent page and count for a filtered list.
    pub fn filtered_browse(
        &mut self,
        request: SearchRequest<'_>,
        scope: ListScope,
        pdf: PdfFilter,
    ) -> Result<BrowsePage, S::Error> {
        self.0.filtered_browse(request, scope, pdf)
    }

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
}

impl<S: IndexMaintenance> Library<S> {
    /// Rebuild the index without modifying bibliographic records.
    pub fn rebuild_search_index(&mut self) -> Result<(), S::Error> {
        self.0.rebuild_search_index()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct ReadOnly;

    impl ReferenceSearch for ReadOnly {
        type Error = std::convert::Infallible;

        fn search(&mut self, request: SearchRequest<'_>) -> Result<SearchPage, Self::Error> {
            Ok(SearchPage {
                generation: request.generation,
                total: 0,
                records: Vec::new(),
            })
        }

        fn filtered_browse(
            &mut self,
            request: SearchRequest<'_>,
            _: ListScope,
            _: PdfFilter,
        ) -> Result<BrowsePage, Self::Error> {
            Ok(BrowsePage {
                page: self.search(request)?,
                labels: Vec::new(),
                memberships: Vec::new(),
                trash_entries: Vec::new(),
            })
        }
    }

    #[test]
    fn searching_needs_neither_registration_nor_index_maintenance()
    -> Result<(), std::convert::Infallible> {
        let mut api = Library::new(ReadOnly);
        let request = SearchRequest {
            filter: SearchFilter::TitleContains("sample"),
            sort: SearchSort::Registration,
            offset: 0,
            limit: 10,
            generation: 7,
        };
        assert_eq!(api.search(request)?.generation, 7);
        assert!(api.browse_trash(request)?.page.records.is_empty());
        Ok(())
    }
}
