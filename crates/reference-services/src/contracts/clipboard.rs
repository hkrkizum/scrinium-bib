//! Async clipboard replies must still belong to the current copy action.
use reference_domain::ReferenceId;
use std::path::PathBuf;

/// Shared by all library and child windows in the application.
#[derive(Default)]
pub struct Copies(u64);

/// Identity of the copy action independently of database requests.
#[derive(Clone, Copy)]
pub struct Ticket(u64);

impl Copies {
    /// A synchronous writer supersedes pending work without requesting a reply.
    pub fn invalidate(&mut self) {
        self.0 = self.0.wrapping_add(1);
    }

    /// Begin a deferred copy and retain its identity until completion.
    pub fn start(&mut self) -> Ticket {
        self.invalidate();
        Ticket(self.0)
    }

    /// A newer copy action takes precedence regardless of completion order.
    pub fn current(&self, ticket: Ticket) -> bool {
        self.0 == ticket.0
    }
}

/// Carry the original selection and formatting through the worker.
pub struct KeyCopy {
    pub generation: u64,
    pub ids: Vec<ReferenceId>,
    /// Only needed for a context menu targeting an unselected row.
    pub selection: Option<Vec<ReferenceId>>,
    pub format: String,
    pub formatted: bool,
    pub ticket: Ticket,
}

impl KeyCopy {
    /// Require the original query and selection in citation order.
    pub fn matches(&self, copies: &Copies, generation: u64, ids: &[ReferenceId]) -> bool {
        self.generation == generation
            && copies.current(self.ticket)
            && self.selection.as_deref().unwrap_or(&self.ids) == ids
    }
}

/// Identity of one open catalog. Reopening a path starts a new session.
#[derive(Clone, Default)]
pub struct PublicationSession(std::sync::Arc<()>);

impl PublicationSession {
    /// Only copies of this session authorize a queued publication.
    pub fn owns(&self, request: &PublishRequest) -> bool {
        std::sync::Arc::ptr_eq(&self.0, &request.session.0)
    }
}

/// Only these fields are needed to commit a citation to a project.
pub struct PublishRequest {
    pub session: PublicationSession,
    pub db: PathBuf,
    pub target: String,
    pub ids: Vec<ReferenceId>,
    pub locator: Option<String>,
}

/// A context menu can target a different work from the current selection.
/// Retain the selection for the UI to check when the worker replies.
pub struct ProjectCopy {
    pub publication: PublishRequest,
    pub selection: Vec<ReferenceId>,
    pub generation: u64,
    pub ticket: Ticket,
}

impl ProjectCopy {
    /// Stale results may update the catalog but must never replace the clipboard.
    pub fn current(
        &self,
        copies: &Copies,
        generation: u64,
        selection: &[ReferenceId],
        target: Option<&str>,
    ) -> bool {
        copies.current(self.ticket)
            && self.generation == generation
            && self.selection == selection
            && target == Some(self.publication.target.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_last_copy_can_publish_even_for_identical_ids() {
        let mut copies = Copies::default();
        let keys = copies.start();
        let formatted = copies.start();
        assert!(!copies.current(keys));
        assert!(copies.current(formatted));
        let preview = copies.start();
        assert!(!copies.current(keys));
        assert!(!copies.current(formatted));
        assert!(copies.current(preview));
    }

    #[test]
    fn a_native_copy_or_cut_preempts_an_unchanged_pending_selection() {
        let mut copies = Copies::default();
        let id = ReferenceId(2);
        let request = KeyCopy {
            generation: 12,
            ids: vec![id],
            selection: None,
            format: "key".into(),
            formatted: false,
            ticket: copies.start(),
        };
        copies.invalidate();
        assert!(!request.matches(&copies, 12, &[id]));
        let rich = copies.start();
        copies.invalidate();
        assert!(!copies.current(rich));
        let next = copies.start();
        assert!(copies.current(next));
    }

    #[test]
    fn a_context_menu_copy_requires_the_original_selection_not_the_clicked_row() {
        let selected = ReferenceId(1);
        let target = ReferenceId(2);
        let mut copies = Copies::default();
        let request = KeyCopy {
            generation: 7,
            ids: vec![target],
            selection: Some(vec![selected]),
            format: "key".into(),
            formatted: false,
            ticket: copies.start(),
        };
        assert!(request.matches(&copies, 7, &[selected]));
        assert!(!request.matches(&copies, 7, &[target]));
        assert!(!request.matches(&copies, 7, &[]));
        assert!(!request.matches(&copies, 8, &[selected]));
        copies.invalidate();
        assert!(!request.matches(&copies, 7, &[selected]));
    }

    #[test]
    fn stale_and_reordered_selections_discard_the_entire_reply() {
        let a = ReferenceId(1);
        let b = ReferenceId(2);
        let mut copies = Copies::default();
        let request = KeyCopy {
            generation: 42,
            ids: vec![a, b],
            selection: None,
            format: "quarto".into(),
            formatted: false,
            ticket: copies.start(),
        };
        assert!(request.matches(&copies, 42, &[a, b]));
        assert!(!request.matches(&copies, 43, &[a, b]));
        assert!(!request.matches(&copies, 42, &[b, a]));
        assert!(!request.matches(&copies, 42, &[b]));
        assert!(!request.matches(&copies, 42, &[]));
        copies.start();
        assert!(!request.matches(&copies, 42, &[a, b]));
    }
}
