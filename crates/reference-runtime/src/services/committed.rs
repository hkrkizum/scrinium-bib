//! After-commit operations survive a closed panel or a detached receiver.
pub use super::renderer::Indexing;
use super::semantic::jobs::Change;
pub(crate) use super::semantic::jobs::persist_pending as persist_indexes;
use crate::config::changes;
use reference_domain::ReferenceId;
use std::path::Path;

pub enum Commit {
    Paper(ReferenceId),
    Attachment(ReferenceId),
    RepairedLinks,
    Import(i64),
    Merged,
    Organization,
}

impl Commit {
    /// Announce a desktop commit and schedule any automatic index work.
    pub fn announce(self, db: &Path) {
        self.announce_with_indexing(db, &Indexing::default());
    }

    /// Publish one commit independently of the lifetime of its submitting view.
    pub fn announce_with_indexing(self, db: &Path, indexing: &Indexing) {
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
        indexing.schedule(db, index);
    }
}
