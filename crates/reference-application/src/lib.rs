//! Registration, editing, classification, trash and search use cases.

pub mod advanced;
mod appraisal;
pub mod duplicates;
pub mod identifiers;
mod labels;
mod library;
pub mod naming;
pub mod pdf;
mod research;
mod review;
mod search;
mod snapshot;
mod sort;
pub mod transfer;
mod trash;
mod viewport;
mod worksheet;

pub use crate::appraisal::AppraisalStore;
pub use crate::labels::{LabelError, LabelStore};
pub use crate::library::{
    EditError, EditOutcome, Library, ReferenceEditor, ReferenceReader, ReferenceRegistration,
    ReferenceStore, RegistrationError,
};
pub use crate::research::{ResearchError, ResearchStore};
pub use crate::review::ReviewStore;
pub use crate::search::{
    BrowsePage, IndexMaintenance, ReferenceSearch, SearchFilter, SearchPage, SearchRequest,
    SearchResults,
};
pub use crate::snapshot::{ResearchSnapshotReader, WorksheetSession};
pub use crate::sort::{SearchSort, SortColumn, SortDirection};
pub use crate::trash::{Cleanup, TrashEntry, TrashError, TrashStore};
pub use crate::viewport::{
    ListChunk, ListIndex, ListPdf, ListRow, ListScope, ListStore, ListWindow, PdfFilter,
};
pub use crate::worksheet::{ThemeEdit, WorksheetStore};
