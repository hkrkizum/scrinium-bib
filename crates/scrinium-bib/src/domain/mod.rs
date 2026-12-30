//! Desktop rules independent of rendering, application services and storage.
//! With default features off, only the shared bibliographic domain is available.

/// Uncommitted bibliographic edits and validation.
pub mod form;
/// Bounded paging and row positions.
pub mod pagination;
/// Ordered work selection for citations.
pub mod picks;
/// Selection, membership and safe deletion.
pub mod selection;
