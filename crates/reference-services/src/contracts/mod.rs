//! Data shared across UI, settings and worker boundaries.
//! Keep these contracts independent of GPUI, the database and publication services.
mod clipboard;
mod search;

pub use self::clipboard::{Copies, KeyCopy, ProjectCopy, PublishRequest, Ticket};
pub use self::search::{Query, Scope, SearchField};
