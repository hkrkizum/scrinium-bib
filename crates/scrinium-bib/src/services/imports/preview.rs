//! Borrow display data from the sealed transfer. Only the service can obtain
//! the complete storage plan, including the path checks and retry receipts.
use reference_application::transfer::{Action, Status};
use reference_domain::{
    Bibliography, Reference,
    reconcile::{Choice, Selection},
};
use reference_import::ImportedRecord;
use reference_storage::transfer;

#[derive(Clone)]
pub(crate) struct Preview(pub(super) transfer::Preview);

/// A borrowed presentation of one row. The adapter retains all attachments
/// and provenance, so scrolling a large import does not clone its records.
pub(crate) struct PreviewRow<'a> {
    raw: &'a transfer::PreviewRow,
    pub(crate) record: &'a ImportedRecord,
    pub(crate) status: Status,
    pub(crate) existing: Option<&'a Reference>,
    pub(crate) key: &'a str,
    pub(crate) missing: usize,
}

impl<'a> PreviewRow<'a> {
    fn view(raw: &'a transfer::PreviewRow) -> Self {
        Self {
            raw,
            record: &raw.record,
            status: raw.status,
            existing: raw.existing.as_ref(),
            key: &raw.key,
            missing: raw.missing,
        }
    }

    pub(crate) fn identifier_conflict(&self) -> bool {
        self.raw.identifier_conflict()
    }

    pub(crate) fn merged_from(&self) -> Option<&str> {
        self.raw.merged_from()
    }

    pub(crate) fn changes(&self, selected: &Selection) -> Vec<Choice> {
        self.raw.changes(selected)
    }

    pub(crate) fn fill_blanks(&self) -> Selection {
        self.raw.fill_blanks()
    }

    pub(crate) fn reconciled(&self, selected: &Selection) -> Result<Bibliography, &'static str> {
        self.raw.reconciled(selected).map_err(|_| "import-stale")
    }
}

impl Preview {
    pub(crate) fn rows(&self) -> impl ExactSizeIterator<Item = PreviewRow<'_>> {
        self.0.rows.iter().map(PreviewRow::view)
    }

    pub(crate) fn row(&self, index: usize) -> Option<PreviewRow<'_>> {
        self.0.rows.get(index).map(PreviewRow::view)
    }

    pub(crate) fn conflicting_targets(&self, actions: &[Action]) -> Option<usize> {
        self.0.conflicting_targets(actions)
    }

    pub(crate) fn resumed_from(&self) -> Option<i64> {
        self.0.resumed_from()
    }

    pub(crate) fn pdf_retry(&self, index: usize) -> bool {
        self.0.pdf_retry(index)
    }

    pub(crate) fn recheck_copy(&self, row: usize, slot: usize) -> bool {
        self.0.recheck_copy(row, slot)
    }

    pub(crate) fn requires_approval(&self, row: usize, slot: usize) -> bool {
        self.0.requires_approval(row, slot)
    }

    pub(crate) fn attachment_approved(&self, row: usize, slot: usize) -> bool {
        self.0.attachment_approved(row, slot)
    }

    pub(crate) fn approve_attachment(
        &mut self,
        row: usize,
        slot: usize,
        approve: bool,
    ) -> Result<(), &'static str> {
        self.0
            .approve_attachment(row, slot, approve)
            .map_err(|_| "import-stale")
    }

    pub(crate) fn clear_row_approvals(&mut self, row: usize) {
        self.0.clear_row_approvals(row);
    }

    pub(crate) fn clear_approvals(&mut self) {
        self.0.clear_approvals();
    }
}
