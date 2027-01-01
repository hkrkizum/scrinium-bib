//! Search provenance and two-stage review. A record is a search occurrence,
//! a report is an enrolled work, and several reports may describe one study.
use crate::{
    research::{Decision, ReportId, ResearchAction, ResearchEvent, ResearchRow},
    worksheet::{date, short, text},
};
use std::collections::{BTreeMap, BTreeSet};

/// One search or import, even if no reports were retrieved.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SearchSpec {
    /// Database, register or other source.
    pub source: String,
    /// Search expression as executed.
    pub query: String,
    /// Actual search date, independent of the time the user logged it.
    pub date: String,
    /// Text fields and restrictions searched.
    pub target: String,
    /// Retrieval method or import type.
    pub method: String,
    /// Optional model identity and precision.
    pub model: String,
    /// Optional index generation or extraction version.
    pub index_version: String,
    /// Required when the batch repeats an already recorded report.
    pub duplicate_reason: String,
}

impl SearchSpec {
    /// Verify single-line labels, real civil dates and the deduplication rationale.
    pub fn valid(&self, has_duplicates: bool) -> bool {
        !self.source.is_empty()
            && date(&self.date)
            && [&self.source, &self.method, &self.model, &self.index_version]
                .into_iter()
                .all(|v| short(v))
            && text(&self.query)
            && text(&self.target)
            && text(&self.duplicate_reason)
            && (!has_duplicates || !self.duplicate_reason.trim().is_empty())
    }
}

/// The same report may occur any number of times, including in a single search.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Record {
    /// Immutable bibliographic identity.
    pub report: ReportId,
    /// Already identified in this project when the record was added.
    pub duplicate: bool,
}

impl Record {
    /// Preserve every occurrence and mark repeats against earlier project searches
    /// and earlier positions in this same batch.
    pub fn identify(mut seen: BTreeSet<ReportId>, reports: &[ReportId]) -> Vec<Self> {
        reports
            .iter()
            .map(|&report| Self {
                report,
                duplicate: !seen.insert(report),
            })
            .collect()
    }
}

/// A project-specific, ordered set of search records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Batch {
    /// Library-local sequence number of the search or import.
    pub id: i64,
    /// Time of registration in Unix seconds.
    pub recorded_at: i64,
    /// Search settings at the time of the search.
    pub spec: SearchSpec,
    /// All occurrences in input order, including duplicates.
    pub records: Vec<Record>,
}

/// A full-text outcome. Lack of access is not an eligibility decision.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FullDecision {
    /// Report eligible for the review.
    Include,
    /// Full text assessed and ineligible.
    Exclude,
    /// Waiting for a decision.
    Hold,
    /// A copy of the full report could not be obtained.
    Unavailable,
}

/// Explicit full-text judgment and optional grouping of multiple reports.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullAssessment {
    /// Outcome of full-text review.
    pub decision: FullDecision,
    /// Reason for ineligibility, mandatory on exclusion.
    pub reason: String,
    /// Independent reviewer comments.
    pub note: String,
    /// Exact study identifier within the project. Blank means a distinct study.
    pub study: String,
}

impl FullAssessment {
    /// A named study requires inclusion; the exclusion rationale is a single category.
    pub fn valid(&self) -> bool {
        short(&self.study)
            && (self.study.is_empty() || self.decision == FullDecision::Include)
            && short(&self.reason)
            && (self.decision != FullDecision::Exclude || !self.reason.is_empty())
            && text(&self.note)
    }
}

/// One append-only decision tied to the exact first-pass acceptance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FullEvent {
    /// Ordered sequence of full-text decisions.
    pub revision: i64,
    /// Time in Unix seconds.
    pub recorded_at: i64,
    /// Accepted title/abstract decision revision.
    pub first: i64,
    /// Identity retained through removal.
    pub report: ReportId,
    /// Reviewer input at this revision.
    pub value: FullAssessment,
}

/// Immutable history loaded for one project.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Review {
    /// Searches ordered by registration.
    pub batches: Vec<Batch>,
    /// Every full-text decision, including superseded ones, in revision order.
    pub history: Vec<FullEvent>,
}

/// PRISMA source lists. Occurrences in records and duplicates keep multiplicity;
/// all other rows represent distinct reports or one representative per study.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Flow {
    /// All identified records.
    pub records: Vec<ReportId>,
    /// Repeat records, before screening.
    pub duplicates: Vec<ReportId>,
    /// Active reports with no recorded search.
    pub manual: Vec<ReportId>,
    /// Identified reports no longer available to screening.
    pub inactive: Vec<ReportId>,
    /// Unique reports submitted to primary screening, including pending.
    pub screened: Vec<ReportId>,
    /// Awaiting an explicit title/abstract decision.
    pub first_pending: Vec<ReportId>,
    /// Rejected before full-text review.
    pub first_excluded: Vec<ReportId>,
    /// Primary exclusion reasons.
    pub first_reasons: BTreeMap<String, Vec<ReportId>>,
    /// Reports sought for full-text review.
    pub sought: Vec<ReportId>,
    /// Reports not retrieved.
    pub unavailable: Vec<ReportId>,
    /// Full-text decisions outstanding.
    pub full_pending: Vec<ReportId>,
    /// Reports with an eligibility decision.
    pub assessed: Vec<ReportId>,
    /// Ineligible after full-text review.
    pub full_excluded: Vec<ReportId>,
    /// Full-text exclusion reasons.
    pub full_reasons: BTreeMap<String, Vec<ReportId>>,
    /// All included reports, before grouping.
    pub included: Vec<ReportId>,
    /// First included report of each distinct study.
    pub studies: Vec<ReportId>,
}

impl Flow {
    /// Verify all headline totals independently of the UI.
    pub fn consistent(&self) -> bool {
        self.records.len() + self.manual.len()
            == self.duplicates.len() + self.screened.len() + self.inactive.len()
            && self.screened.len()
                == self.first_pending.len() + self.first_excluded.len() + self.sought.len()
            && self.sought.len()
                == self.unavailable.len() + self.full_pending.len() + self.assessed.len()
            && self.assessed.len() == self.full_excluded.len() + self.included.len()
            && self.first_reasons.values().map(Vec::len).sum::<usize>() == self.first_excluded.len()
            && self.full_reasons.values().map(Vec::len).sum::<usize>() == self.full_excluded.len()
            && self.studies.len() <= self.included.len()
            && self.screened.iter().collect::<BTreeSet<_>>().len() == self.screened.len()
    }
}

impl Review {
    /// A changed primary decision or re-enrollment cannot reactivate a former decision.
    pub fn current(&self, first: &ResearchEvent) -> Option<&FullEvent> {
        self.history
            .iter()
            .rev()
            .find(|entry| entry.first == first.revision && entry.report == first.report)
    }

    /// Project-wide counts with drill-down to every record and report.
    pub fn flow(&self, rows: &[ResearchRow]) -> Flow {
        let mut flow = Flow::default();
        let mut identified = BTreeSet::new();
        for record in self.batches.iter().flat_map(|b| &b.records) {
            flow.records.push(record.report);
            identified.insert(record.report);
            if record.duplicate {
                flow.duplicates.push(record.report);
            }
        }
        let latest: BTreeMap<_, _> = self
            .history
            .iter()
            .map(|entry| ((entry.first, entry.report), &entry.value))
            .collect();
        let mut studies = BTreeSet::new();
        for row in rows {
            let id = row.latest.report;
            if !identified.remove(&id) {
                flow.manual.push(id);
            }
            flow.screened.push(id);
            let ResearchAction::Screened(first) = &row.latest.action else {
                flow.first_pending.push(id);
                continue;
            };
            match first.decision() {
                Decision::Hold => flow.first_pending.push(id),
                Decision::Exclude => {
                    flow.first_excluded.push(id);
                    flow.first_reasons
                        .entry(first.note().to_owned())
                        .or_default()
                        .push(id);
                }
                Decision::Include => {
                    flow.sought.push(id);
                    let Some(full) = latest.get(&(row.latest.revision, id)) else {
                        flow.full_pending.push(id);
                        continue;
                    };
                    match full.decision {
                        FullDecision::Hold => flow.full_pending.push(id),
                        FullDecision::Unavailable => flow.unavailable.push(id),
                        FullDecision::Exclude => {
                            flow.assessed.push(id);
                            flow.full_excluded.push(id);
                            flow.full_reasons
                                .entry(full.reason.clone())
                                .or_default()
                                .push(id);
                        }
                        FullDecision::Include => {
                            flow.assessed.push(id);
                            flow.included.push(id);
                            if full.study.is_empty() || studies.insert(&full.study) {
                                flow.studies.push(id);
                            }
                        }
                    }
                }
            }
        }
        flow.inactive.extend(identified);
        flow
    }
}
