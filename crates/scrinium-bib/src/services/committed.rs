//! After-commit operations survive a closed panel or a detached receiver.
use super::{renderer::schedule_index, semantic::jobs::Change};
use crate::config::changes;
use reference_domain::ReferenceId;
use std::path::Path;

pub(crate) enum Commit {
    Paper(ReferenceId),
    Attachment(ReferenceId),
    RepairedLinks,
    Import(i64),
    Merged,
    Organization,
}

impl Commit {
    pub(crate) fn announce(self, db: &Path) {
        let index = match self {
            Self::Paper(id) => {
                changes::paper_changed(db, id);
                Change::Paper(id)
            }
            Self::Attachment(id) => {
                changes::attachment_changed(db, id);
                Change::Attachment(id)
            }
            Self::Import(batch) => {
                changes::changed(db);
                Change::Import(batch, -1)
            }
            Self::RepairedLinks | Self::Merged => {
                changes::changed(db);
                Change::Reconcile(0)
            }
            Self::Organization => return changes::changed(db),
        };
        schedule_index(db, index);
    }
}
