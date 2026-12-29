//! Verify the chosen CSL branch for each locator, after citation sorting.
use super::{page, visit};
use crate::{Cite, Warning};
use hayagriva::citationberg::{
    IndependentStyle, LayoutRenderingElement, TextTarget,
    taxonomy::{NumberOrPageVariable, NumberVariable, Variable},
};
use hayagriva::{ElemMeta, Rendered};
use std::collections::HashSet;

pub(crate) const HIDDEN_PAGE: &str = "Style omits page locator";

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
            _ => return,
        };
        attrs.suffix.get_or_insert_default().push_str("locator");
        found = true;
    };
    visit(&mut style.citation.layout.elements, &mut mark);
    for definition in &mut style.macros {
        visit(&mut definition.children, &mut mark);
    }
    found.then_some(style)
}

pub(super) fn check(
    clusters: &[Vec<Cite>],
    output: &Rendered,
    probe: Option<&Rendered>,
    warnings: &mut Vec<Warning>,
) {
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
                main.is_some() && marked.is_some() && main != marked
            });
            if !printed && warned.insert(cite.id) {
                warnings.push(Warning {
                    id: cite.id,
                    message: HIDDEN_PAGE.into(),
                });
            }
        }
    }
}
