//! Present marker changes without reading the manuscript again.
use super::label;
use crate::services::operations::projects::impact::{Change, Meaning};

fn describe(value: &Option<Meaning>) -> &str {
    match value {
        None => label("project-syntax-plain"),
        Some(Meaning::Malformed) => label("project-syntax-malformed"),
        Some(Meaning::Citation(text)) => text,
    }
}

pub(super) fn description(change: &Change) -> String {
    format!(
        "{} {} \u{b7} {}    {}  \u{2192}  {}",
        label("project-syntax-paragraph"),
        change.paragraph,
        change.column,
        describe(&change.old),
        describe(&change.new),
    )
}
