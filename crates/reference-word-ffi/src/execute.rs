//! Execute one approved Word transaction without retrying uncertain writes.

use crate::document::{Automation, Duplicate, Target};
use reference_word::{
    Blocked, Operation, Plan, Session, Snapshot, Step,
    field::Citation,
    protocol::{Cluster, Work},
};
use std::collections::HashSet;

pub(crate) enum Action {
    Insert(Work),
    Cite(Cluster),
    Edit(Cluster),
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
    RemoveDuplicate(Duplicate),
    Step(Step, Option<String>),
    Cite(Citation),
    RefreshCitations,
    Retarget { old: String, new: String },
}

// Validate and encode every addition before the first Word write.
// One request creates or changes exactly one field, regardless of source count.
fn prepare_cluster(
    target: &Target<impl Automation>,
    snapshot: &Snapshot,
    plan: Plan,
    cluster: Cluster,
) -> Result<Vec<Write>, Blocked> {
    if target.editing() {
        let previous = target.cluster(snapshot)?;
        if previous.works.first().map(|w| w.record().library_id)
            != cluster.works.first().map(|w| w.record().library_id)
        {
            return Err(Blocked::SourceChanged);
        }
    }
    let citation = Citation::new(plan.cited_tags, cluster.options)?;
    if citation.tags.len() != cluster.works.len() {
        return Err(Blocked::AmbiguousSource);
    }
    let mut writes = Vec::new();
    let mut bibliography = false;
    for step in plan.steps {
        match &step {
            Step::AddSource { tag, record } => {
                let work = citation
                    .tags
                    .iter()
                    .zip(&cluster.works)
                    .find(|(name, _)| *name == tag)
                    .map(|(_, w)| w)
                    .filter(|w| w.record() == *record)
                    .ok_or(Blocked::SourceChanged)?;
                let xml = work.source_xml(tag, None)?;
                writes.push(Write::Step(step, Some(xml)));
            }
            Step::UpdateBibliography => bibliography = true,
            _ => return Err(Blocked::UnsupportedFields),
        }
    }
    writes.push(Write::Cite(citation));
    if bibliography {
        writes.push(Write::Step(Step::UpdateBibliography, None));
    }
    Ok(writes)
}

// Word Source.XML is read-only. For an approved correction, add an immutable
// successor and retarget the old citations instead of deleting a cited source.
fn prepare(
    target: &Target<impl Automation>,
    snapshot: &Snapshot,
    action: Action,
    plan: Plan,
) -> Result<Vec<Write>, Blocked> {
    match action {
        Action::Cite(cluster) | Action::Edit(cluster) => {
            prepare_cluster(target, snapshot, plan, cluster)
        }
        Action::Refresh if !snapshot.citations.is_empty() => Ok(vec![
            Write::RefreshCitations,
            Write::Step(Step::UpdateBibliography, None),
        ]),
        Action::Correct(work) => {
            let old = cited(snapshot, &work)?;
            let [
                Step::ReplaceSource { tag, record },
                Step::UpdateCitations { tag: update },
                rest @ ..,
            ] = plan.steps.as_slice()
            else {
                // The library and Word versions are already identical.
                return if matches!(plan.steps.as_slice(), [] | [Step::UpdateBibliography]) {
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
        action => plan
            .steps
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

#[cfg(test)]
pub(crate) fn commit<T: Automation>(
    session: &mut Session,
    id: u64,
    target: &Target<T>,
    expected: &Snapshot,
    action: Action,
) -> Result<(), Interrupted> {
    commit_reviewed(session, id, target, expected, action, |_| false)
}

/// Run once on the Word STA. Never clear a pending
/// operation after an attempted write failed: the caller must reconcile it.
pub(crate) fn commit_reviewed<T: Automation>(
    session: &mut Session,
    id: u64,
    target: &Target<T>,
    expected: &Snapshot,
    action: Action,
    approve: impl FnOnce(&[Duplicate]) -> bool,
) -> Result<(), Interrupted> {
    if matches!(&action, Action::Edit(_)) != target.editing() {
        return Err(Blocked::UnsupportedFields.into());
    }
    let current = target.snapshot();
    let live = current.as_ref().map_err(|e| *e);
    let plan = match &action {
        Action::Cite(cluster) | Action::Edit(cluster) => {
            cluster.validate().map_err(|_| Blocked::UnsupportedFields)?;
            session.begin_cluster(
                id,
                expected,
                live,
                cluster.works.iter().map(Work::record).collect(),
                target.editing(),
            )?
        }
        Action::Insert(work) => {
            session.begin(id, expected, live, Operation::Insert(work.record()))?
        }
        Action::Correct(work) => session.begin(
            id,
            expected,
            live,
            Operation::ApplyCorrection(work.record()),
        )?,
        Action::Bibliography => session.begin(id, expected, live, Operation::CreateBibliography)?,
        Action::Refresh => session.begin(id, expected, live, Operation::Refresh)?,
    };
    // Only an explicit bibliography command can ask for a cleanup. The
    // automatic refresh following an insertion or correction never does.
    let review = matches!(action, Action::Bibliography | Action::Refresh);
    let prepared = prepare(target, expected, action, plan).and_then(|steps| {
        if review {
            let pairs = target.review_duplicates()?;
            if !pairs.is_empty() {
                if !approve(&pairs) {
                    return Ok(vec![]);
                }
                if target.snapshot()? != *expected || target.review_duplicates()? != pairs {
                    return Err(Blocked::DocumentChanged);
                }
                return Ok(pairs
                    .into_iter()
                    .map(Write::RemoveDuplicate)
                    .chain(steps)
                    .collect());
            }
        }
        Ok(steps)
    });
    let writes = match prepared {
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
            Write::RemoveDuplicate(pair) => target.remove_duplicate(&pair),
            Write::Step(step, xml) => target.apply(&step, xml.as_deref()),
            Write::Cite(citation) => target.cite(&citation),
            Write::RefreshCitations => target.refresh_citations(),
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
