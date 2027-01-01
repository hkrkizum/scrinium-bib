//! Bounded comparisons of an example against a local style catalog.
use super::{journals, model};
use reference_citation::{RichText, catalog::Catalog, similarity};
use reference_domain::Reference;

#[cfg(test)]
#[path = "recommend_tests.rs"]
mod tests;

/// Maximum styles scored per request.
pub const BATCH: usize = 64;

/// Apply the local dictionary to a private copy before scoring the next batch.
pub fn compare(
    catalog: &Catalog,
    locale: &str,
    mut work: Reference,
    example: &str,
    start: usize,
    count: usize,
) -> reference_citation::Result<Vec<Row>> {
    if example.trim().is_empty() || example.chars().count() > 4096 {
        return Err(reference_citation::Error::Invalid(
            "Invalid style example".into(),
        ));
    }
    journals::apply(std::slice::from_mut(&mut work))?;
    Ok(rank(catalog, locale, &work, example, start, count))
}

/// A rendered local style and its score against the example.
pub struct Row {
    /// Style ID.
    pub id: String,
    /// Style title.
    pub title: String,
    /// Similarity score.
    pub percent: u8,
    /// Bounded citation and entry excerpt.
    pub preview: String,
}

// Mark contiguous raised runs for scoring even when CSL splits their formatting.
fn text(line: Option<&RichText>) -> String {
    let mut out = String::new();
    let mut raised = false;
    for run in line.into_iter().flatten() {
        if run.superscript && !raised {
            out.push('^');
        }
        out.push_str(&run.text);
        raised = run.superscript;
    }
    out
}

fn rank(
    catalog: &Catalog,
    locale: &str,
    work: &Reference,
    example: &str,
    start: usize,
    count: usize,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for style in catalog.styles().iter().skip(start).take(count.min(BATCH)) {
        let output = catalog.resolve(&style.id).and_then(|resolved| {
            model::format(&resolved.xml, locale, std::slice::from_ref(work), &[])
        });
        // One unsupported or unreadable style only increases the skipped count.
        let Ok(output) = output else { continue };
        let citation = text(output.citations.first());
        let entry = text(output.bibliography.first());
        rows.push(Row {
            id: style.id.clone(),
            title: style.title.clone(),
            percent: similarity::score(example, &citation, &entry),
            preview: format!("{citation}   {entry}").chars().take(180).collect(),
        });
    }
    rows.sort_by_key(|row| std::cmp::Reverse(row.percent));
    rows
}
