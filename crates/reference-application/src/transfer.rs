//! Import decisions and batch summaries shared by the desktop and storage.
//! The adapter owns the private source and destination validation state.
use reference_domain::reconcile::Selection;

/// Conservative outcome of matching a single source row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Status {
    /// No competing record or reserved key.
    New,
    /// Already imported or exactly identical.
    Existing,
    /// The same source identifier now contains a different record.
    Changed,
    /// Uncertain match, conflicting identifiers or repeated input.
    Ambiguous,
    /// Explicitly consolidated original. Never write without field approval.
    Merged,
    /// Already deleted. Never silently recreate it.
    Trashed,
    /// Incomplete bibliography.
    Invalid,
    /// The requested citation key is reserved.
    KeyConflict,
}

/// Decision confirmed by the user for one preview row.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    /// Ignore this row for now.
    Skip,
    /// Register a new work.
    Insert,
    /// Replace the displayed original, preserving the key.
    Update,
    /// Apply only explicitly selected fields on a verified match.
    Reconcile,
    /// Keep local edits and reconcile previously missing files.
    Keep,
    /// Explicitly register a separate publication using the proposed key.
    Separate,
}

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
