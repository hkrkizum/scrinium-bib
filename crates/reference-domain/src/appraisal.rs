//! Report-level repeated measurements and user-defined risk assessments.

use crate::worksheet::SavedEvidence;

/// A single observation. Different arms and time points remain independent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Appraisal {
    /// One author's reported result, without automatic unit conversion.
    Measurement {
        /// Arm or comparison group.
        group: String,
        /// Follow-up or measurement time.
        time: String,
        /// Outcome being recorded.
        outcome: String,
        /// Verbatim estimate, optionally including uncertainty.
        value: String,
        /// Optional unit, empty for a dimensionless result.
        unit: String,
    },
    /// One domain of the reviewer's own risk of bias assessment.
    Risk {
        /// Instrument or local rubric.
        method: String,
        /// Version of the rubric.
        version: String,
        /// Assessment target, such as an outcome.
        target: String,
        /// Assessed domain.
        domain: String,
        /// Reviewer judgment, never an inferred score.
        judgement: String,
        /// Required rationale.
        reason: String,
    },
}

impl Appraisal {
    /// Each label must be explicit. Only the unit is optional. Avoid
    /// interpreting a judgment or parsing a formatted estimate as a scalar.
    pub fn valid(&self) -> bool {
        fn clean(text: &str, multiline: bool) -> bool {
            text == text.trim()
                && text.len() <= if multiline { 16_384 } else { 512 }
                && !text
                    .chars()
                    .any(|c| c.is_control() && !(multiline && matches!(c, '\n' | '\r' | '\t')))
        }
        let labels = |items: &[&str]| items.iter().all(|s| !s.is_empty() && clean(s, false));
        match self {
            Self::Measurement {
                group,
                time,
                outcome,
                value,
                unit,
            } => labels(&[group, time, outcome, value]) && clean(unit, false),
            Self::Risk {
                method,
                version,
                target,
                domain,
                judgement,
                reason,
            } => {
                labels(&[method, version, target, domain, judgement])
                    && !reason.is_empty()
                    && clean(reason, true)
            }
        }
    }
}

/// An independently editable row with an optional snapshot of a confirmed PDF source.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    /// Persistent local identifier.
    pub id: i64,
    /// Check this revision before edits or removals.
    pub revision: i64,
    /// Data recorded by the reviewer.
    pub value: Appraisal,
    /// Original citation retained across later edits to worksheet values.
    pub source: Option<SavedEvidence>,
}
