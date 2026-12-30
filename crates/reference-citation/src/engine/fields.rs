//! Journal advisories are conditional on the actual bibliography branch.

use super::style::locales;
use crate::{Result, Warning, mapping};
use hayagriva::{
    BibliographyDriver, BibliographyRequest, CitationItem, CitationRequest, Entry,
    citationberg::{IndependentStyle, LocaleCode},
    types::{EntryType, FormatString},
};
use reference_domain::ReferenceId;

pub(super) fn check(
    style: &IndependentStyle,
    locale: Option<&LocaleCode>,
    id: ReferenceId,
    entry: &Entry,
    warnings: &mut Vec<Warning>,
) -> Result<()> {
    let Some(journal) = entry
        .parents()
        .first()
        .filter(|p| *p.entry_type() == EntryType::Periodical)
    else {
        return Ok(());
    };
    // Fill one absent field at a time on a throwaway copy. Checking the XML
    // for a variable is insufficient: DOI may be conditional, and short
    // container titles may be requested only for other publication types.
    let files = locales()?;
    let mut advise = |copy: Entry, marker: &str, message: &str| {
        let mut driver = BibliographyDriver::new();
        let item = CitationItem::with_locator(&copy, None);
        driver.citation(CitationRequest::new(
            vec![item],
            style,
            locale.cloned(),
            files,
            None,
        ));
        let output = driver.finish(BibliographyRequest::new(style, locale.cloned(), files));
        if let Some(bib) = output.bibliography
            && let Some(item) = bib.items.first()
            && (format!("{:#}", item.content)
                .to_ascii_lowercase()
                .contains(marker)
                || item.first_field.as_ref().is_some_and(|label| {
                    format!("{label:#}").to_ascii_lowercase().contains(marker)
                }))
        {
            warnings.push(Warning {
                id,
                message: message.into(),
            });
        }
    };
    if let Some(title) = journal.title().filter(|title| title.short.is_none()) {
        let mut copy = entry.clone();
        let mut parents = copy.parents().to_vec();
        let marker = "scriniumjournalprobe";
        if let Some(parent) = parents.first_mut() {
            parent.set_title(FormatString::with_short(title.value.to_str(), marker));
        }
        copy.set_parents(parents);
        advise(copy, marker, mapping::MISSING_ABBREVIATION);
    }
    if entry.doi().is_none() {
        let mut copy = entry.clone();
        copy.set_doi("10.0000/scriniumdoiprobe".into());
        advise(copy, "scriniumdoiprobe", "Missing DOI");
    }
    Ok(())
}
