//! Async clipboard replies must still belong to the current copy action.
use reference_domain::ReferenceId;

/// Shared by all library and child windows in the application.
#[derive(Default)]
pub(crate) struct Copies(u64);

/// Identity of the copy action independently of database requests.
#[derive(Clone, Copy)]
pub(crate) struct Ticket(u64);

impl Copies {
    /// Invalidate pending writers before starting any clipboard operation.
    pub(crate) fn start(&mut self) -> Ticket {
        self.0 = self.0.wrapping_add(1);
        Ticket(self.0)
    }

    /// A newer copy action takes precedence regardless of completion order.
    pub(crate) fn current(&self, ticket: Ticket) -> bool {
        self.0 == ticket.0
    }
}

/// Carry the original selection and formatting through the worker.
pub(crate) struct KeyCopy {
    pub generation: u64,
    pub ids: Vec<ReferenceId>,
    pub format: String,
    pub formatted: bool,
    pub ticket: Ticket,
}

impl KeyCopy {
    /// Require the original query and selection in citation order.
    pub(crate) fn matches(&self, copies: &Copies, generation: u64, ids: &[ReferenceId]) -> bool {
        self.generation == generation && copies.current(self.ticket) && self.ids == ids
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
    fn stale_and_reordered_selections_discard_the_entire_reply() {
        let a = ReferenceId(1);
        let b = ReferenceId(2);
        let mut copies = Copies::default();
        let request = KeyCopy {
            generation: 42,
            ids: vec![a, b],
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
