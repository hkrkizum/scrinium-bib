//! Desktop rules independent of rendering, application services and storage.
//! With default features off, only the shared bibliographic domain is available.

/// Numeric suggestions for evidence captured from a PDF.
pub mod candidate;
/// Uncommitted bibliographic edits and validation.
pub mod form;
/// Bounded paging and row positions.
pub mod pagination;
/// Ordered work selection for citations.
pub mod picks;
/// Screening queue order and source record counts.
pub mod review_list;
/// Selection, membership and safe deletion.
pub mod selection;
/// Draft handling while inspecting a source PDF.
pub mod worksheet;
