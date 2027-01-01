//! Search vocabulary shared by settings, saved views and the worker.
use reference_application::{PdfFilter, SearchFilter, SearchRequest, SearchSort};
use reference_domain::LabelId;

/// Choose one source for a page of matching works.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Scope {
    All,
    Label(LabelId),
    Trash,
}

impl From<Scope> for reference_application::ListScope {
    fn from(scope: Scope) -> Self {
        match scope {
            Scope::All => Self::Active(None),
            Scope::Label(id) => Self::Active(Some(id)),
            Scope::Trash => Self::Trash,
        }
    }
}

/// Field selected in the library search bar.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SearchField {
    Advanced,
    Title,
    Author,
    Container,
    Year,
    Doi,
    Pmid,
    Abstract,
    Tag,
    CitationKey,
}

/// Owned equivalent of a search request for crossing the thread boundary.
#[derive(Clone)]
pub struct Query {
    pub field: SearchField,
    pub term: String,
    pub scope: Scope,
    pub pdf: PdfFilter,
    pub sort: SearchSort,
    pub offset: u32,
    pub limit: u32,
    pub generation: u64,
}

impl Query {
    /// Trash actions depend only on the selected scope, never on search text.
    pub fn in_trash(&self) -> bool {
        self.scope == Scope::Trash
    }

    /// Clearing the text filter keeps the selected scope.
    pub fn request(&self) -> SearchRequest<'_> {
        SearchRequest {
            filter: match (self.field, self.term.as_str()) {
                (_, "") => SearchFilter::TitleContains(""),
                (SearchField::Advanced, term) => SearchFilter::Advanced(term),
                (SearchField::Title, term) => SearchFilter::TitleContains(term),
                (SearchField::Author, term) => SearchFilter::AuthorContains(term),
                (SearchField::Container, term) => SearchFilter::ContainerContains(term),
                (SearchField::Year, term) => SearchFilter::Year(term),
                (SearchField::Doi, term) => SearchFilter::Doi(term),
                (SearchField::Pmid, term) => SearchFilter::Pmid(term),
                (SearchField::Abstract, term) => SearchFilter::AbstractContains(term),
                (SearchField::Tag, term) => SearchFilter::TagContains(term),
                (SearchField::CitationKey, term) => SearchFilter::CitationKey(term),
            },
            sort: self.sort,
            offset: self.offset,
            limit: self.limit,
            generation: self.generation,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_trash_scope_enables_restore_and_purge() {
        let mut query = Query {
            field: SearchField::Advanced,
            term: "Trash".into(),
            scope: Scope::All,
            pdf: PdfFilter::With,
            sort: SearchSort::Registration,
            offset: 15,
            limit: 15,
            generation: 2,
        };
        assert!(!query.in_trash());
        query.scope = Scope::Label(LabelId(9));
        assert!(!query.in_trash());
        query.scope = Scope::Trash;
        assert!(query.in_trash());
        query.term.clear();
        assert!(query.in_trash());
    }
}
