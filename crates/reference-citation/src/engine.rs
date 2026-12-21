//! Render an ordered citation session and its bibliography together.

mod runs;
mod suffix;

use crate::{Cite, Error, LOCALES, Rendered, Result, Warning, mapping, validation};
use hayagriva::citationberg::taxonomy::{Locator, NumberVariable, Variable};
use hayagriva::citationberg::{
    Collapse, IndependentStyle, LayoutRenderingElement, Locale, LocaleCode, LocaleFile, NamesChild,
};
use hayagriva::{
    BibliographyDriver, BibliographyRequest, CitationItem, CitationRequest, Entry, LocatorPayload,
    SpecificLocator,
};
use reference_domain::{Reference, ReferenceId};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::thread;

/// Format all citation sites using one independent style and the requested locale.
/// An empty locale follows the style. Only cited records enter the bibliography.
pub fn render(
    xml: &str,
    locale: &str,
    references: &[Reference],
    clusters: &[Vec<Cite>],
) -> Result<Rendered> {
    if clusters.is_empty() || clusters.iter().any(Vec::is_empty) {
        return Err(Error::Invalid("Empty citation group".into()));
    }
    if !locale.is_empty() && !validation::valid_locale(locale) {
        return Err(Error::Invalid("Invalid output locale".into()));
    }
    validation::validate(xml)?;
    // Complex CSL macros can exhaust the default Windows worker stack. Joining
    // explicitly also turns an upstream panic into a failed, unpublished result.
    thread::scope(|scope| {
        thread::Builder::new()
            .stack_size(16 * 1024 * 1024)
            .spawn_scoped(scope, || session(xml, locale, references, clusters))?
            .join()
            .map_err(|_| Error::Invalid("Style processor failed".into()))?
    })
}

fn locales() -> Result<&'static [Locale]> {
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

fn parse(xml: &str) -> Result<IndependentStyle> {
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

fn session(
    xml: &str,
    locale: &str,
    references: &[Reference],
    clusters: &[Vec<Cite>],
) -> Result<Rendered> {
    let style = parse(xml)?;
    let locale = (!locale.is_empty()).then(|| LocaleCode(locale.into()));
    let mut warnings = Vec::new();
    let mut sources: HashMap<_, _> = references.iter().map(|r| (r.id, r)).collect();
    if sources.len() != references.len() {
        return Err(Error::Invalid("Conflicting reference IDs".into()));
    }
    let mut entries = HashMap::new();
    for cite in clusters.iter().flatten() {
        if let std::collections::hash_map::Entry::Vacant(slot) = entries.entry(cite.id) {
            let work = sources.get(&cite.id).ok_or_else(mismatch)?;
            slot.insert(mapping::entry(work, &mut warnings)?);
        }
    }
    if let Some(lang) = locale.as_ref().or(style.default_locale.as_ref())
        && !LOCALES.iter().any(|(tag, _)| *tag == lang.0)
    {
        warnings.push(Warning {
            id: clusters.iter().flatten().next().ok_or_else(mismatch)?.id,
            message: "Locale data incomplete; fallback terms may apply".into(),
        });
    }
    let before = warnings.len();
    let mut result = process(&style, locale.clone(), &entries, clusters, &mut warnings)?;
    if let Some(compat) = suffix::complete_apa(xml, &mut entries, &result)? {
        warnings.truncate(before);
        result = process(&compat, locale, &entries, clusters, &mut warnings)?;
    }
    let bibliography = result.bibliography.ok_or_else(mismatch)?;
    if bibliography.items.len() != entries.len() || result.citations.len() != clusters.len() {
        return Err(mismatch());
    }
    let mut output = Rendered {
        hanging_indent: bibliography.hanging_indent,
        warnings,
        ..Default::default()
    };
    for mut citation in result.citations {
        if style.citation.collapse == Some(Collapse::Year) {
            runs::year_delimiters(&style.citation, &mut citation.citation);
        }
        output
            .citations
            .push(runs::convert(None, citation.citation)?);
    }
    for item in bibliography.items {
        let id = ReferenceId(item.key.parse().map_err(|_| mismatch())?);
        let source = sources
            .remove(&id)
            .filter(|_| entries.contains_key(&id))
            .ok_or_else(mismatch)?;
        let text = runs::convert(item.first_field, item.content)?;
        if runs::punctuation_conflict(&text, &source.bibliography.title) {
            output.warnings.push(Warning {
                id,
                message: "Check conflicting title punctuation".into(),
            });
        }
        output.bibliography.push(text);
    }
    Ok(output)
}

fn mismatch() -> Error {
    Error::Invalid("Incomplete citation or bibliography".into())
}

// CSL permits an implicit cs:name. Hayagriva 0.10 will suppress a group
// containing authors when cs:names has only cs:label or cs:substitute.
// Expand that default only in memory; a bare substitute inherits its parent.
fn expand_names(elements: &mut [LayoutRenderingElement]) {
    for element in elements {
        match element {
            LayoutRenderingElement::Names(names) => {
                if names.name().is_none() && !names.children.is_empty() {
                    names
                        .children
                        .insert(0, NamesChild::Name(Default::default()));
                }
                for child in &mut names.children {
                    if let NamesChild::Substitute(s) = child {
                        expand_names(&mut s.children);
                    }
                }
            }
            LayoutRenderingElement::Group(group) => expand_names(&mut group.children),
            LayoutRenderingElement::Choose(choice) => {
                expand_names(&mut choice.if_.children);
                for branch in &mut choice.else_if {
                    expand_names(&mut branch.children);
                }
                if let Some(branch) = &mut choice.otherwise {
                    expand_names(&mut branch.children);
                }
            }
            _ => {}
        }
    }
}

fn page(cite: &Cite) -> Option<&str> {
    cite.page
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
}

fn process(
    style: &IndependentStyle,
    locale: Option<LocaleCode>,
    entries: &HashMap<ReferenceId, Entry>,
    clusters: &[Vec<Cite>],
    warnings: &mut Vec<Warning>,
) -> Result<hayagriva::Rendered> {
    let files = locales()?;
    let mut driver = BibliographyDriver::new();
    let has_locator = style
        .citation
        .layout
        .find_variable_element(Variable::Number(NumberVariable::Locator), &style.macros)
        .is_some();
    let mut warned = HashSet::new();
    let uncollapsed = std::cell::OnceCell::new();
    for cluster in clusters {
        let mut items = Vec::with_capacity(cluster.len());
        for cite in cluster {
            let entry = entries.get(&cite.id).ok_or_else(mismatch)?;
            let locator =
                page(cite).map(|text| SpecificLocator(Locator::Page, LocatorPayload::Str(text)));
            if locator.is_some() && !has_locator && warned.insert(cite.id) {
                warnings.push(Warning {
                    id: cite.id,
                    message: "Style omits page locator".into(),
                });
            }
            items.push(CitationItem::with_locator(entry, locator));
        }
        // Range collapse would discard a locator on a middle number.
        let current = if has_locator
            && style.citation.collapse == Some(Collapse::CitationNumber)
            && items.len() >= 3
            && items.iter().any(|item| item.locator.is_some())
        {
            uncollapsed.get_or_init(|| {
                let mut copy = style.clone();
                copy.citation.collapse = None;
                copy
            })
        } else {
            style
        };
        driver.citation(CitationRequest::new(
            items,
            current,
            locale.clone(),
            files,
            None,
        ));
    }
    Ok(driver.finish(BibliographyRequest::new(style, locale, files)))
}
