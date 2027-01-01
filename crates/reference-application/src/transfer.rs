//! Import decisions and batch summaries shared by the desktop and storage.
//! The adapter owns the private source and destination validation state.
mod input;
pub mod matching;
pub use self::input::{Format, ImportedRecord, Parse, ParseError, Parser};
use reference_domain::reconcile::Selection;

pub use reference_domain::transfer::{Action, Decision, Status, conflicting_targets};

/// Explicit selections, keyed by zero-based preview row.
pub type Selections = std::collections::BTreeMap<usize, Selection>;

/// Counters for a completed, cancelled or interrupted batch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// Local operation number.
    pub batch: i64,
    /// Display name chosen for the source library.
    pub source: String,
    /// Start time of the batch in SQLite UTC format.
    pub started: String,
    /// Input record count.
    pub total: usize,
    /// Newly registered works.
    pub added: usize,
    /// Existing works including approved changes.
    pub matched: usize,
    /// Approved replacements within the matched count.
    pub updated: usize,
    /// Records awaiting a decision.
    pub review: usize,
    /// Invalid records.
    pub failed: usize,
    /// Explicitly skipped rows, excluded from a subsequent resume.
    pub skipped: usize,
    /// Batch ended without finishing the reviewed file or its PDF copies.
    pub stopped: bool,
    /// Previous run whose unfinished rows were selected for this batch.
    pub resumed_from: Option<i64>,
    /// This run predates persisted cancellation and hash mismatch details.
    pub legacy: bool,
    /// Rows without a durable decision.
    pub pending: usize,
    /// Available managed files in the batch.
    pub attached: usize,
    /// Verified copies counted in attached without rereading a missing source.
    pub reused: usize,
    /// Unavailable or rejected file references.
    pub missing: usize,
    /// Available files within missing held for identifier review.
    pub held: usize,
    /// Hash mismatches within `missing`, unknown for legacy runs.
    pub mismatched: usize,
}

/// Relevant parts of one preview before the first write.
pub struct Reviewed<'a> {
    /// Outcome after matching the catalog and the entire input.
    pub status: Status,
    /// Exact bibliographic target, if any.
    pub existing: Option<&'a reference_domain::Reference>,
    /// Source fields available for reconciliation.
    pub incoming: &'a reference_domain::Bibliography,
    /// The match supports field-by-field reconciliation.
    pub verified: bool,
    /// Only previously missing files may be retried.
    pub files_only: bool,
}

/// Validate the entire set of field selections and retry restrictions before
/// recording a batch. Whole-record decisions are applied one durable row at a time.
pub fn prepare<'a>(
    rows: impl ExactSizeIterator<Item = Reviewed<'a>>,
    actions: &[Action],
    fields: &Selections,
) -> Option<std::collections::BTreeMap<usize, reference_domain::Bibliography>> {
    if rows.len() != actions.len()
        || fields.len() != actions.iter().filter(|a| **a == Action::Reconcile).count()
    {
        return None;
    }
    let mut partials = std::collections::BTreeMap::new();
    for (index, (row, &action)) in rows.zip(actions).enumerate() {
        if row.files_only || action == Action::Reconcile {
            row.status.decision(action, row.verified, row.files_only)?;
        }
        if action == Action::Reconcile {
            partials.insert(
                index,
                reference_domain::reconcile::apply(
                    &row.existing?.bibliography,
                    row.incoming,
                    fields.get(&index)?,
                )?,
            );
        }
    }
    Some(partials)
}

impl ImportedRecord {
    /// Keep explicit local key spellings as labels. Public IDs and generated
    /// keys get a human-readable label using the configured naming rule.
    pub fn registration_key(
        &self,
        proposed: &str,
        template: &str,
    ) -> Option<reference_domain::CitationKey> {
        let key = reference_domain::CitationKey::new(proposed)?;
        if self.key.as_deref() == Some(proposed)
            && reference_domain::citation_token(proposed).is_none()
        {
            return Some(key);
        }
        let template = if template.is_empty() {
            "{author}-{year}"
        } else {
            template
        };
        Some(key.with_label(crate::naming::label_stem(template, &self.work)))
    }
}
