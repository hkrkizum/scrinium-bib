//! Render an ordered citation session and its bibliography together.

mod fields;
mod locator;
mod runs;
mod style;
mod suffix;

use self::locator::page;
use self::style::{locales, mismatch, parse};

use crate::{Cite, Error, LOCALES, Rendered, Result, Warning, mapping, validation};
use hayagriva::citationberg::{Collapse, IndependentStyle, LocaleCode};
use hayagriva::{
    BibliographyDriver, BibliographyRequest, CitationItem, CitationRequest, Entry, LocatorPayload,
    SpecificLocator,
};
use reference_domain::{Reference, ReferenceId};
use std::collections::HashMap;
use std::thread;

/// Whether a group can omit its author in the selected independent style.
/// The processor still verifies that the rendered item has an author to remove.
pub fn supports_author_suppression(xml: &str, group_size: usize) -> bool {
    group_size == 1 && xml == crate::BUILTINS[1]
}

/// Format all citation sites using one independent style and the requested locale.
/// An empty locale follows the style. Only cited records enter the bibliography.
pub fn render(
    xml: &str,
    locale: &str,
    references: &[Reference],
    clusters: &[Vec<Cite>],
) -> Result<Rendered> {
    match render_sites(xml, locale, references, clusters, &[])? {
        Checked::Complete(output) | Checked::HiddenPage(output) => Ok(output),
    }
}

// A preview can display a warning where a document must reject the output.
pub(crate) enum Checked {
    Complete(Rendered),
    HiddenPage(Rendered),
}

pub(crate) fn render_sites(
    xml: &str,
    locale: &str,
    references: &[Reference],
    clusters: &[Vec<Cite>],
    suppress_author: &[bool],
) -> Result<Checked> {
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
            .spawn_scoped(scope, || {
                session(xml, locale, references, clusters, suppress_author)
            })?
            .join()
            .map_err(|_| Error::Invalid("Style processor failed".into()))?
    })
}

fn session(
    xml: &str,
    locale: &str,
    references: &[Reference],
    clusters: &[Vec<Cite>],
    suppress_author: &[bool],
) -> Result<Checked> {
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
            let entry = slot.insert(mapping::entry_with(
                work,
                &mut warnings,
                mapping::AbbreviationCheck::DeferToStyle,
            )?);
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
    let hidden_page = if with_pages {
        let audit = probe
            .as_ref()
            .map(|probe| process(probe, locale, &entries, clusters, true))
            .transpose()?;
        locator::warn_hidden(clusters, &result, audit.as_ref(), &mut warnings)
    } else {
        false
    };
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
        let text = if suppress_author.get(index) == Some(&true) {
            if !supports_author_suppression(xml, clusters[index].len()) {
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
    Ok(if hidden_page {
        Checked::HiddenPage(output)
    } else {
        Checked::Complete(output)
    })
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
