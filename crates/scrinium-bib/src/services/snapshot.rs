//! Bind snapshot validation to the local library.
pub(crate) use reference_domain::selection::distinct;
use reference_domain::Reference;
use reference_storage::SqliteStore;
use std::path::Path;

/// Reject changed selections before publishing.
pub(crate) fn unchanged(db:&Path,works:&[Reference])->bool{
    reference_services::publication::unchanged(works,|ids|SqliteStore::read_selection(db,ids))
}
