//! Execute one approved Word transaction without retrying uncertain writes.

use crate::document::{Automation, Target};
use reference_word::{Blocked, Operation, Session, Snapshot, Step, protocol::Work};
use std::collections::HashSet;

pub(crate) enum Action {
    Insert(Work),
    /// Requires approval of the exact diff shown for this work and snapshot.
    Correct(Work),
    Bibliography,
    Refresh,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Interrupted {
    pub(crate) cause: Blocked,
    /// Confirmed steps and total intended steps. The next step is uncertain.
    pub(crate) progress: Option<(usize, usize)>,
}

impl From<Blocked> for Interrupted {
    fn from(cause: Blocked) -> Self {
        Self {
            cause,
            progress: None,
        }
    }
}

fn cited<'a>(snapshot: &'a Snapshot, work: &Work) -> Result<&'a str, Blocked> {
    let record = work.record();
    let mut matches = snapshot.sources.iter().filter(|s| {
        s.managed.as_ref().is_some_and(|m| {
            m.library_id == record.library_id && m.reference_id == record.reference_id
        })
    });
    let source = matches.next().ok_or(Blocked::MissingSource)?;
    if matches.next().is_some()
        || snapshot
            .sources
            .iter()
            .filter(|s| s.tag.eq_ignore_ascii_case(&source.tag))
            .count()
            != 1
    {
        return Err(Blocked::AmbiguousSource);
    }
    if source
        .managed
        .as_ref()
        .is_none_or(|r| r.fingerprint != source.fingerprint)
    {
        return Err(Blocked::SourceChanged);
    }
    if !snapshot.citations.iter().any(|(_, tag)| *tag == source.tag) {
        return Err(Blocked::MissingSource);
    }
    Ok(&source.tag)
}

pub(crate) fn differences<T: Automation>(
    target: &Target<T>,
    snapshot: &Snapshot,
    work: &Work,
) -> Result<String, Blocked> {
    snapshot.check_access()?;
    let tag = cited(snapshot, work)?;
    if target.snapshot()? != *snapshot {
        return Err(Blocked::DocumentChanged);
    }
    work.differences(&target.source_xml(tag)?)
}

enum Write {
    Step(Step, Option<String>),
    Retarget { old: String, new: String },
}

// Word Source.XML is read-only. For an approved correction, add an immutable
// successor and retarget the old citations instead of deleting a cited source.
fn prepare(snapshot: &Snapshot, action: Action, steps: Vec<Step>) -> Result<Vec<Write>, Blocked> {
    match action {
        Action::Correct(work) => {
            let old = cited(snapshot, &work)?;
            let [
                Step::ReplaceSource { tag, record },
                Step::UpdateCitations { tag: update },
                rest @ ..,
            ] = steps.as_slice()
            else {
                // The library and Word versions are already identical.
                return if matches!(steps.as_slice(), [] | [Step::UpdateBibliography]) {
                    Ok(vec![])
                } else {
                    Err(Blocked::UnsupportedFields)
                };
            };
            if tag != old || update != old || !matches!(rest, [] | [Step::UpdateBibliography]) {
                return Err(Blocked::DocumentChanged);
            }
            let occupied = snapshot
                .sources
                .iter()
                .map(|s| s.tag.to_lowercase())
                .collect::<HashSet<_>>();
            let new = (2..=occupied.len() + 2)
                .map(|version| format!("SCR{}_{version}", record.reference_id.0))
                .find(|tag| !occupied.contains(&tag.to_ascii_lowercase()))
                .ok_or(Blocked::AmbiguousSource)?;
            let xml = work.source_xml(&new, Some(old))?;
            let mut writes = vec![
                Write::Step(
                    Step::AddSource {
                        tag: new.clone(),
                        record: record.clone(),
                    },
                    Some(xml),
                ),
                Write::Retarget {
                    old: old.to_owned(),
                    new,
                },
            ];
            if !rest.is_empty() {
                writes.push(Write::Step(Step::UpdateBibliography, None));
            }
            Ok(writes)
        }
        action => steps
            .into_iter()
            .map(|step| {
                let xml = match (&step, &action) {
                    (Step::AddSource { tag, .. }, Action::Insert(work)) => {
                        Some(work.source_xml(tag, None)?)
                    }
                    (
                        Step::AddSource { .. }
                        | Step::ReplaceSource { .. }
                        | Step::UpdateCitations { .. },
                        _,
                    ) => return Err(Blocked::UnsupportedFields),
                    _ => None,
                };
                Ok(Write::Step(step, xml))
            })
            .collect(),
    }
}

/// Run once on the Word STA, after any user prompts. Never clear a pending
/// operation after an attempted write failed: the caller must reconcile it.
pub(crate) fn commit<T: Automation>(
    session: &mut Session,
    id: u64,
    target: &Target<T>,
    expected: &Snapshot,
    action: Action,
) -> Result<(), Interrupted> {
    let operation = match &action {
        Action::Insert(work) => Operation::Insert(work.record()),
        Action::Correct(work) => Operation::ApplyCorrection(work.record()),
        Action::Bibliography => Operation::CreateBibliography,
        Action::Refresh => Operation::Refresh,
    };
    let live = target.snapshot();
    let plan = session.begin(id, expected, live.as_ref().map_err(|e| *e), operation)?;
    let writes = match prepare(expected, action, plan.steps) {
        Ok(steps) => steps,
        Err(cause) => {
            // XML generation and all checks above are read-only.
            session.confirm(id)?;
            return Err(cause.into());
        }
    };
    let total = writes.len();
    for (completed, write) in writes.into_iter().enumerate() {
        let result = match write {
            Write::Step(step, xml) => target.apply(&step, xml.as_deref()),
            Write::Retarget { old, new } => target.retarget(&old, &new),
        };
        result.map_err(|cause| Interrupted {
            cause,
            progress: Some((completed, total)),
        })?;
    }
    session.confirm(id)?;
    Ok(())
}
