//! Search only the current decisions and visible observations of allowed reports.
use crate::services::semantic::literal::matching;
use reference_domain::{
    ReferenceId,
    project::ResearchSnapshot,
    research::ResearchAction,
    worksheet::{Cell, FieldId},
};
use std::collections::HashSet;

pub(crate) enum NoteSource {
    Screening,
    Full,
    Field(FieldId, String),
}

pub(crate) struct NoteMatch {
    pub work: ReferenceId,
    pub title: String,
    pub text: String,
    pub source: NoteSource,
}

pub(crate) fn find(
    book: &ResearchSnapshot,
    needle: &str,
    ids: &[ReferenceId],
    limit: usize,
) -> Vec<NoteMatch> {
    let ids: HashSet<_> = ids.iter().copied().collect();
    let mut results = Vec::new();
    let current = book
        .review
        .history
        .iter()
        .map(|e| ((e.first, e.report), &e.value))
        .collect::<std::collections::BTreeMap<_, _>>();
    for row in &book.rows {
        if results.len() >= limit {
            break;
        }
        if !ids.contains(&row.work) {
            continue;
        }
        let mut add = |text, source| {
            if results.len() == limit {
                return;
            }
            results.push(NoteMatch {
                work: row.work,
                title: row.title.clone(),
                text,
                source,
            })
        };
        if let ResearchAction::Screened(a) = &row.latest.action
            && let Some(text) = matching(a.note(), needle)
        {
            add(text, NoteSource::Screening);
        }
        if let Some(full) = current.get(&(row.latest.revision, row.latest.report)) {
            for value in [&full.reason, &full.note, &full.study] {
                if let Some(text) = matching(value, needle) {
                    add(text, NoteSource::Full);
                }
            }
        }
        for field in book.fields.iter().filter(|f| !f.spec.hidden) {
            if let Some(Cell::Value(raw)) = book.cells.get(&(row.latest.report, field.id))
                && let Some(text) = matching(raw, needle)
            {
                add(text, NoteSource::Field(field.id, field.spec.name.clone()));
            }
        }
    }
    results
}
