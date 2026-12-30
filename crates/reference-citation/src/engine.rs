//! Render an ordered citation session and its bibliography together.

mod fields;
mod locator;
pub(crate) use self::locator::HIDDEN_PAGE;
mod runs;
mod suffix;

use crate::{Cite, Error, LOCALES, Rendered, Result, Warning, mapping, validation};
use hayagriva::citationberg::{
    Collapse, IndependentStyle, LayoutRenderingElement, Locale, LocaleCode, LocaleFile, NamesChild,
};
use hayagriva::{
    BibliographyDriver, BibliographyRequest, CitationItem, CitationRequest, Entry, LocatorPayload,
    SpecificLocator,
};
use reference_domain::{Reference, ReferenceId};
use std::collections::HashMap;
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
    render_sites(xml, locale, references, clusters, &[])
}

pub(crate) fn render_sites(
    xml: &str,
    locale: &str,
    references: &[Reference],
    clusters: &[Vec<Cite>],
    sites: &[crate::document::Site],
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
            .spawn_scoped(scope, || session(xml, locale, references, clusters, sites))?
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
    sites: &[crate::document::Site],
) -> Result<Rendered> {
    let style = parse(xml)?;
    let locale = (!locale.is_empty()).then(|| LocaleCode(locale.into()));
    let mut warnings = Vec::new();
    let mut sources: HashMap<_, _> = references.iter().map(|r| (r.id, r)).collect();
    if sources.len() != references.len() {
        return Err(Error::Invalid("Conflicting reference IDs".into()));
    }
    let mut entries = HashMap::new();
    let mut metadata = Vec::new();
    for cite in clusters.iter().flatten() {
        if let std::collections::hash_map::Entry::Vacant(slot) = entries.entry(cite.id) {
            let work = sources.get(&cite.id).ok_or_else(mismatch)?;
            let entry = slot.insert(mapping::entry(work, &mut metadata)?);
            // The mapper reports absent metadata without knowing the style.
            // Only raise this advisory if its abbreviation will be used.
            warnings.extend(
                metadata
                    .drain(..)
                    .filter(|w| w.message != "Missing journal abbreviation"),
            );
            fields::check(&style, locale.as_ref(), cite.id, entry, &mut warnings)?;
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
    let with_pages = clusters.iter().flatten().any(|item| page(item).is_some());
    let mut probe = with_pages.then(|| locator::probe(&style)).flatten();
    let mut result = process(&style, locale.clone(), &entries, clusters, probe.is_some())?;
    if style.citation.disambiguate_add_year_suffix
        && let Some(compat) =
            suffix::complete_apa(xml, &mut entries, &sources, &result, &mut warnings)?
    {
        if probe.is_some() {
            probe = locator::probe(&compat);
        }
        result = process(&compat, locale.clone(), &entries, clusters, probe.is_some())?;
    }
    if with_pages {
        let audit = probe
            .as_ref()
            .map(|probe| process(probe, locale, &entries, clusters, true))
            .transpose()?;
        locator::check(clusters, &result, audit.as_ref(), &mut warnings);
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
    for (index, mut citation) in result.citations.into_iter().enumerate() {
        if style.citation.collapse == Some(Collapse::Year) {
            runs::year_delimiters(&style.citation, &mut citation.citation);
        }
        let text = if sites.get(index).is_some_and(|site| site.suppress_author) {
            if xml != crate::BUILTINS[1] || clusters[index].len() != 1 {
                return Err(mismatch());
            }
            runs::without_apa_author(citation.citation)?
        } else {
            runs::convert(None, citation.citation)?
        };
        output.citations.push(text);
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
        output.bibliography_ids.push(id);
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

fn visit(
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
    has_locator: bool,
) -> Result<hayagriva::Rendered> {
    let files = locales()?;
    let mut driver = BibliographyDriver::new();
    let uncollapsed = std::cell::OnceCell::new();
    for cluster in clusters {
        let mut items = Vec::with_capacity(cluster.len());
        for cite in cluster {
            let entry = entries.get(&cite.id).ok_or_else(mismatch)?;
            let locator = page(cite).map(|text| {
                let (label, value) = locator::split(text);
                SpecificLocator(label, LocatorPayload::Str(value))
            });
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
