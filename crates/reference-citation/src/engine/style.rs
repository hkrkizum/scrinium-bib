//! Prepare bundled locales and independent CSL styles for the processor.
use crate::{Error, LOCALES, Result};
use hayagriva::citationberg::{
    Collapse, IndependentStyle, LayoutRenderingElement, Locale, LocaleFile, NamesChild,
};
use std::sync::OnceLock;

pub(super) fn locales() -> Result<&'static [Locale]> {
    static PARSED: OnceLock<Option<Vec<Locale>>> = OnceLock::new();
    PARSED
        .get_or_init(|| {
            LOCALES
                .iter()
                .map(|(_, xml)| LocaleFile::from_xml(xml).ok().map(Locale::from))
                .collect()
        })
        .as_deref()
        .ok_or_else(|| Error::Invalid("Invalid bundled locale".into()))
}

pub(super) fn parse(xml: &str) -> Result<IndependentStyle> {
    let mut style = IndependentStyle::from_xml(xml)
        .map_err(|_| Error::Invalid("Invalid independent style".into()))?;
    let bibliography = style.bibliography.as_mut().ok_or_else(mismatch)?;
    // A tie in the citation's name/year sort is broken in bibliography
    // order, so the suffixed years in a single group read a, b, ...
    if style.citation.collapse == Some(Collapse::Year)
        && style.citation.disambiguate_add_year_suffix
        && let (Some(cite), Some(bib)) = (&mut style.citation.sort, &bibliography.sort)
    {
        cite.keys.extend_from_slice(&bib.keys);
    }
    expand_names(&mut bibliography.layout.elements);
    expand_names(&mut style.citation.layout.elements);
    for m in &mut style.macros {
        expand_names(&mut m.children);
    }
    Ok(style)
}

pub(super) fn mismatch() -> Error {
    Error::Invalid("Incomplete citation or bibliography".into())
}

// CSL permits an implicit cs:name. Hayagriva 0.10 will suppress a group
// containing authors when cs:names has only cs:label or cs:substitute.
// Expand that default only in memory; a bare substitute inherits its parent.
fn expand_names(elements: &mut [LayoutRenderingElement]) {
    visit(elements, &mut |element| {
        if let LayoutRenderingElement::Names(names) = element
            && names.name().is_none()
            && !names.children.is_empty()
        {
            names
                .children
                .insert(0, NamesChild::Name(Default::default()));
        }
    });
}

pub(super) fn visit(
    elements: &mut [LayoutRenderingElement],
    action: &mut impl FnMut(&mut LayoutRenderingElement),
) {
    for element in elements {
        action(element);
        match element {
            LayoutRenderingElement::Names(names) => {
                for child in &mut names.children {
                    if let NamesChild::Substitute(s) = child {
                        visit(&mut s.children, action);
                    }
                }
            }
            LayoutRenderingElement::Group(group) => visit(&mut group.children, action),
            LayoutRenderingElement::Choose(choice) => {
                visit(&mut choice.if_.children, action);
                for branch in &mut choice.else_if {
                    visit(&mut branch.children, action);
                }
                if let Some(branch) = &mut choice.otherwise {
                    visit(&mut branch.children, action);
                }
            }
            _ => {}
        }
    }
}
