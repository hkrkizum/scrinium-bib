//! Shared identity and first-pass screening rules for research projects.
//! These concepts carry no writing destination or attachment permissions.
use crate::{CitationKey, ReferenceId, citation_id, citation_token};

/// Random, persistent identity of a research project, independent of its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ProjectId(pub [u8; 16]);

/// A report is one published work. Several reports may describe one study.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ReportId(pub [u8; 16]);

impl ReportId {
    /// Only registered works have a public identity. Never guess from an alias.
    pub fn of(key: &CitationKey) -> Option<Self> {
        citation_token(key.public_id()?).map(Self)
    }

    /// Return the stable ID shared with the bibliography.
    pub fn citation_id(self) -> String {
        citation_id(self.0)
    }
}

/// A validated research question and its short display name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectSpec {
    name: String,
    objective: String,
}

fn note_text(text: &str) -> Option<String> {
    let trimmed = text.trim();
    (trimmed.len() <= 16_384
        && !text
            .chars()
            .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t')))
    .then(|| trimmed.to_owned())
}

impl ProjectSpec {
    /// Accept a single-line name up to 512 bytes and an optional multiline objective.
    pub fn new(name: &str, objective: &str) -> Option<Self> {
        if name.chars().any(char::is_control) || name.trim().is_empty() || name.trim().len() > 512 {
            return None;
        }
        Some(Self {
            name: name.trim().to_owned(),
            objective: note_text(objective)?,
        })
    }

    /// Display name within this library.
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Research question or objective, possibly empty.
    pub fn objective(&self) -> &str {
        &self.objective
    }
}

/// A saved research project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResearchProject {
    /// Identity used for all project operations.
    pub id: ProjectId,
    /// Current name and objective.
    pub spec: ProjectSpec,
}

/// A manual title/abstract decision. Inclusion does not publish a citation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Advance to full-text review.
    Include,
    /// Exclude with a reason.
    Exclude,
    /// Leave undecided for follow-up.
    Hold,
}

/// A first-pass decision and its project-specific explanation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assessment {
    decision: Decision,
    note: String,
}

impl Assessment {
    /// Require a reason for exclusion. Notes can span lines and use up to 16 KiB.
    pub fn new(decision: Decision, note: &str) -> Option<Self> {
        let note = note_text(note)?;
        if decision == Decision::Exclude && note.is_empty() {
            return None;
        }
        Some(Self { decision, note })
    }

    /// Outcome selected by the reviewer.
    pub fn decision(&self) -> Decision {
        self.decision
    }

    /// Reviewer comment or exclusion reason.
    pub fn note(&self) -> &str {
        &self.note
    }
}

/// Each change records one explicit action, with no implicit verdict on entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResearchAction {
    /// Initial participation or a fresh screening after removal.
    Joined,
    /// Removed from the active set, retaining the review trail.
    Removed,
    /// A recorded decision for this project only.
    Screened(Assessment),
}

/// A single entry in one project's review trail.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResearchEvent {
    /// The project that owns this change.
    pub project: ProjectId,
    /// Stable identity of the report.
    pub report: ReportId,
    /// Monotonic local sequence, also used for optimistic concurrency.
    pub revision: i64,
    /// UTC time in Unix seconds. Event order uses the revision.
    pub recorded_at: i64,
    /// Membership change or first-pass assessment.
    pub action: ResearchAction,
}

/// A lightweight table row with live bibliography values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResearchRow {
    /// The latest event for this project and report.
    pub latest: ResearchEvent,
    /// Local handle for opening the shared reference.
    pub work: ReferenceId,
    /// Current title from the library.
    pub title: String,
    /// Publication year, when known.
    pub year: Option<i32>,
}

impl ResearchEvent {
    /// A removal ends participation even when its previous assessment was positive.
    pub fn active(&self) -> bool {
        self.action != ResearchAction::Removed
    }

    /// A proposed edit must refer to the current active enrollment.
    pub fn current(&self, latest: Option<&Self>) -> bool {
        self.active() && latest == Some(self)
    }

    /// Only an explicit first-pass inclusion can advance to full review.
    pub fn eligible_for_full_review(&self) -> bool {
        matches!(&self.action, ResearchAction::Screened(a) if a.decision() == Decision::Include)
    }
}

/// Case-insensitive search for a reference target in the same project.
pub struct TargetQuery(Vec<String>);

impl TargetQuery {
    /// Split once for the full set of candidates.
    pub fn new(query: &str) -> Self {
        Self(
            query
                .to_lowercase()
                .split_whitespace()
                .map(str::to_owned)
                .collect(),
        )
    }

    /// An empty query accepts every active candidate without reading its text.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Each word may match the title, an author or the immutable citation ID.
    pub fn matches(&self, title: &str, authors: &str, report: ReportId) -> bool {
        let text = format!("{title} {authors} {}", report.citation_id()).to_lowercase();
        self.0.iter().all(|word| text.contains(word))
    }
}
