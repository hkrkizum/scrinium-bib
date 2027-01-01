//! Import policy independent of source formats, parsing and persistence.
use crate::{Bibliography, ReferenceId, public_link::numeric_pmid};
use std::collections::HashMap;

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

impl Action {
    /// Whether this action can change a previously registered bibliography.
    pub fn writes_existing(self) -> bool {
        matches!(self, Self::Update | Self::Reconcile)
    }
}

/// Result to record after a legal import action.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Register a new work.
    Add,
    /// Keep the local record.
    Keep,
    /// Change an existing record.
    Update,
    /// Change the survivor while retaining the donor's source identity.
    MergeUpdate,
    /// A valid row was deliberately omitted.
    Skip,
    /// A match still needs review.
    Review,
    /// The input is incomplete.
    Fail,
}

impl Status {
    /// Classify a live match. Exact replay preserves local edits even when
    /// conflicting identifiers rule out automatic field reconciliation.
    pub fn matched(prior: Option<bool>, inconsistent: bool, identical: bool) -> Self {
        if prior == Some(true) {
            Self::Existing
        } else if inconsistent {
            Self::Ambiguous
        } else if identical {
            Self::Existing
        } else if prior.is_some() {
            Self::Changed
        } else {
            Self::Ambiguous
        }
    }

    /// Whole-record choices in default-first order. Field selection requires a verified match.
    pub fn choices(self) -> &'static [Action] {
        match self {
            Self::New => &[Action::Insert, Action::Skip],
            Self::Existing => &[Action::Keep, Action::Skip],
            Self::Changed => &[Action::Skip, Action::Keep, Action::Update],
            Self::Ambiguous | Self::KeyConflict | Self::Merged => &[Action::Skip, Action::Separate],
            Self::Trashed | Self::Invalid => &[Action::Skip],
        }
    }

    /// Validate before publishing this row. Retrying files never changes a work.
    pub fn decision(self, action: Action, verified: bool, files_only: bool) -> Option<Decision> {
        if files_only && !matches!(action, Action::Keep | Action::Skip) {
            return None;
        }
        if action == Action::Reconcile {
            return match self {
                Self::Merged if verified => Some(Decision::MergeUpdate),
                Self::Changed | Self::Existing | Self::Ambiguous if verified => {
                    Some(Decision::Update)
                }
                _ => None,
            };
        }
        if !self.choices().contains(&action) {
            return None;
        }
        Some(match action {
            Action::Skip => match self {
                Self::Invalid => Decision::Fail,
                Self::Existing | Self::New => Decision::Skip,
                _ => Decision::Review,
            },
            Action::Insert | Action::Separate => Decision::Add,
            Action::Keep => Decision::Keep,
            Action::Update => Decision::Update,
            Action::Reconcile => return None,
        })
    }
}

/// Return the first row that would read or overwrite another row's update.
pub fn conflicting_targets(
    rows: impl IntoIterator<Item = (Option<ReferenceId>, Action)>,
) -> Option<usize> {
    let mut targets = HashMap::new();
    for (index, (target, action)) in rows.into_iter().enumerate() {
        let writing = action.writes_existing();
        if (writing || action == Action::Keep)
            && let Some(id) = target
            && let Some(other_writing) = targets.insert(id, writing)
            && (other_writing || writing)
        {
            return Some(index);
        }
    }
    None
}

/// Resolution of a previously used source identifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    /// No previous accepted version.
    Unseen,
    /// One identified work and whether its latest version is an exact match.
    Linked(ReferenceId, bool),
    /// The target was permanently deleted.
    Deleted,
    /// The origin was reused and its current version does not identify a single work.
    Unresolved,
}

struct Version {
    latest_matches: bool,
    ever_matched: bool,
}

/// Replaying a shared source identifier requires a unique current match.
/// Earlier versions and permanent deletions still count as competing evidence.
#[derive(Default)]
pub struct History(HashMap<Option<ReferenceId>, Version>);

impl History {
    /// Feed accepted versions in reverse chronological order.
    pub fn observe(&mut self, id: Option<ReferenceId>, same: bool) {
        let state = self.0.entry(id).or_insert(Version {
            latest_matches: same,
            ever_matched: false,
        });
        state.ever_matched |= same;
    }

    /// Resolve the original owner, including deletion and ambiguity.
    pub fn resolve(mut self) -> Source {
        if self.0.len() > 1 {
            self.0.retain(|_, state| state.ever_matched);
            if self.0.len() != 1 || self.0.values().any(|state| !state.latest_matches) {
                return Source::Unresolved;
            }
        }
        match self.0.into_iter().next() {
            Some((Some(id), state)) => Source::Linked(id, state.latest_matches),
            Some((None, _)) => Source::Deleted,
            None => Source::Unseen,
        }
    }
}

/// Propose a single numeric accession only when the work has no explicit PMID.
pub fn accession(work: &Bibliography) -> Option<(String, String)> {
    if work.pmid.as_deref().is_some_and(|s| !s.trim().is_empty())
        || work.metadata.iter().any(|f| f.name == "pmid")
    {
        return None;
    }
    let mut ids = work
        .metadata
        .iter()
        .filter(|f| f.author.is_none() && f.name == "accession-number")
        .filter_map(|f| numeric_pmid(&f.value).map(|id| (f.value.clone(), id)));
    let (raw, pmid) = ids.next()?;
    ids.all(|(_, id)| id == pmid).then_some((raw, pmid))
}

/// Check that this suggestion was actually supplied by the original EndNote insertion.
pub fn accession_matches(work: &Bibliography, raw: &str, pmid: &str) -> bool {
    work.pmid.as_deref().and_then(numeric_pmid).as_deref() == Some(pmid)
        && !work.metadata.iter().any(|f| f.name == "pmid")
        && work
            .metadata
            .iter()
            .any(|f| f.author.is_none() && f.name == "accession-number" && f.value == raw)
}

/// What an imported PDF slot may do given its prior receipt and the current consent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FileAction {
    /// Copy the exact reviewed source.
    Copy,
    /// Verify an earlier managed copy only.
    Verify,
    /// A new file needs specific consent.
    Hold,
    /// A conflicting row has neither approved input nor prior receipt.
    Unavailable,
}

/// A prior copy alone cannot authorize a replacement on a conflicting record.
pub fn file_action(conflict: bool, available: bool, prior: bool, approved: bool) -> FileAction {
    if !conflict || approved {
        FileAction::Copy
    } else if prior {
        FileAction::Verify
    } else if available {
        FileAction::Hold
    } else {
        FileAction::Unavailable
    }
}

impl Decision {
    /// An approved change to a merged donor never adopts the donor's files.
    pub fn imports_files(self) -> bool {
        matches!(self, Self::Add | Self::Keep | Self::Update)
    }

    /// Only a bibliography change or planned local copy requires index maintenance.
    pub fn changes_index(self, copying: bool) -> bool {
        matches!(self, Self::Add | Self::Update | Self::MergeUpdate)
            || (copying && self.imports_files())
    }
}

/// One decision in a continuation chain, read from the newest run first.
#[derive(Clone, Copy, Debug)]
pub struct RetryLine {
    /// Original input position, unchanged by earlier partial retries.
    pub position: usize,
    /// The bibliography is committed but some files are outstanding.
    pub missing: bool,
    /// Both source identity and the reviewed version still match.
    pub same_input: bool,
    /// Current match for the source record.
    pub status: Status,
    /// Work identified in the current preview.
    pub expected: Option<ReferenceId>,
    /// Work identified in the recorded decision.
    pub saved: Option<ReferenceId>,
}

/// Track which original records and file slots can safely be retried.
pub struct Retry<T> {
    seen: Vec<Option<bool>>,
    has_copies: bool,
    copies: HashMap<(usize, usize), T>,
}

impl<T> Retry<T> {
    /// Older runs without per-file receipts can only retry from the source.
    pub fn new(rows: usize, has_copies: bool) -> Self {
        Self {
            seen: vec![None; rows],
            has_copies,
            copies: HashMap::new(),
        }
    }

    /// A completed row supersedes its ancestors. For incomplete rows,
    /// consult earlier decisions only if they can supply proof of a copy.
    pub fn needs_line(&self, position: usize) -> Option<bool> {
        Some(match self.seen.get(position)? {
            None => true,
            Some(outstanding) => *outstanding && self.has_copies,
        })
    }

    /// Return whether to read this line's receipts. Reject stale identities
    /// and impossible histories, including a retry of a completed row.
    pub fn observe(&mut self, line: RetryLine) -> Option<bool> {
        if !self.needs_line(line.position)? {
            return Some(false);
        }
        let slot = self.seen.get_mut(line.position)?;
        if !line.same_input || (!line.missing && slot.is_some()) {
            return None;
        }
        if line.missing
            && (line.status != Status::Existing
                || line.saved.is_none()
                || line.saved != line.expected)
        {
            return None;
        }
        *slot = Some(line.missing);
        Some(line.missing && self.has_copies)
    }

    /// Preserve the newest proof for each individual attachment slot.
    pub fn inherit(&mut self, position: usize, slot: usize, receipt: T) {
        if self.has_copies && self.seen.get(position) == Some(&Some(true)) {
            self.copies.entry((position, slot)).or_insert(receipt);
        }
    }

    /// Yield original positions in file order and whether only files remain.
    pub fn pending(&self) -> impl Iterator<Item = (usize, bool)> + '_ {
        self.seen
            .iter()
            .enumerate()
            .filter_map(|(pos, state)| match state {
                Some(false) => None,
                other => Some((pos, other.is_some())),
            })
    }

    /// Hand the inherited proofs to the approved continuation without cloning them.
    pub fn into_receipts(self) -> HashMap<(usize, usize), T> {
        self.copies
    }
}
