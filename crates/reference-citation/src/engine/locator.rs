//! Verify the chosen CSL branch for each locator, after citation sorting.
use super::style::visit;
use crate::{Cite, Warning};
use hayagriva::citationberg::{
    IndependentStyle, LayoutRenderingElement, TextTarget,
    taxonomy::{Locator, NumberOrPageVariable, NumberVariable, Variable},
};
use hayagriva::{ElemMeta, Rendered};
use std::collections::HashSet;

pub(super) fn page(cite: &Cite) -> Option<&str> {
    cite.page
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
}

// Different evidence for a value and its unit. A hardcoded "p." cannot
// identify a chapter or section, even if it prints the requested number.
const VALUE: char = '\u{e204}';
const LABEL: char = '\u{e205}';

pub(super) fn split(text: &str) -> (Locator, &str) {
    if let Some(chapter) = text.strip_prefix("chap. ") {
        (Locator::Chapter, chapter)
    } else if let Some(section) = text.strip_prefix("sec. ") {
        (Locator::Section, section)
    } else {
        (Locator::Page, text)
    }
}

// Change only the suffix of nodes printing the locator, never its value.
// A transparent or dummy locator would alter CSL is-numeric and position
// conditions. The probe is never used for preview, saving or copying.
pub(super) fn probe(original: &IndependentStyle) -> Option<IndependentStyle> {
    let mut style = original.clone();
    let mut found = false;
    let mut mark = |node: &mut LayoutRenderingElement| {
        let attrs = match node {
            LayoutRenderingElement::Text(text)
                if matches!(
                    text.target,
                    TextTarget::Variable {
                        var: Variable::Number(NumberVariable::Locator),
                        ..
                    }
                ) =>
            {
                &mut text.affixes
            }
            LayoutRenderingElement::Number(number)
                if number.variable == NumberOrPageVariable::Number(NumberVariable::Locator) =>
            {
                &mut number.affixes
            }
            LayoutRenderingElement::Label(label)
                if label.variable == NumberOrPageVariable::Number(NumberVariable::Locator) =>
            {
                label
                    .label
                    .affixes
                    .suffix
                    .get_or_insert_default()
                    .push(LABEL);
                return;
            }
            _ => return,
        };
        attrs.suffix.get_or_insert_default().push(VALUE);
        found = true;
    };
    visit(&mut style.citation.layout.elements, &mut mark);
    for definition in &mut style.macros {
        visit(&mut definition.children, &mut mark);
    }
    found.then_some(style)
}

pub(super) fn warn_hidden(
    clusters: &[Vec<Cite>],
    output: &Rendered,
    probe: Option<&Rendered>,
    warnings: &mut Vec<Warning>,
) -> bool {
    let mut warned = HashSet::new();
    for (index, cluster) in clusters.iter().enumerate() {
        for (item, cite) in cluster
            .iter()
            .enumerate()
            .filter(|(_, c)| page(c).is_some())
        {
            // Hayagriva retains the caller's item index even for sorted entries.
            let key = ElemMeta::Entry(item);
            let printed = probe.is_some_and(|other| {
                let main = output
                    .citations
                    .get(index)
                    .and_then(|c| c.citation.find_meta(&key));
                let marked = other
                    .citations
                    .get(index)
                    .and_then(|c| c.citation.find_meta(&key));
                let (Some(main), Some(marked)) = (main, marked) else {
                    return false;
                };
                let before = format!("{main:#}");
                let after = format!("{marked:#}");
                let printed =
                    |marker: char| after.matches(marker).count() > before.matches(marker).count();
                printed(VALUE)
                    && (page(cite).is_some_and(|s| split(s).0 == Locator::Page) || printed(LABEL))
            });
            if !printed && warned.insert(cite.id) {
                warnings.push(Warning {
                    id: cite.id,
                    message: "Style omits page locator".into(),
                });
            }
        }
    }
    !warned.is_empty()
}
