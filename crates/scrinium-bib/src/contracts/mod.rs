//! Data shared across UI, settings and worker boundaries.
//! Keep these contracts independent of GPUI, the database and publication services.
mod clipboard;
pub(crate) mod research;
mod search;

pub(crate) use self::clipboard::{Copies, KeyCopy, ProjectCopy, PublishRequest};
pub(crate) use self::search::{Query, Scope, SearchField};
