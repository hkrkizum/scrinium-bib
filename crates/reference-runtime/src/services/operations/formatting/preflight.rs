//! Identify problems in the complete rendered manuscript, before preview truncation.
use reference_application::identifiers;
use reference_citation::{Rendered, Warning};
use reference_domain::Reference;
use std::collections::HashMap;

/// Warning emitted when a requested locator is missing.
pub const LOCATOR: &str = "Style omits page locator";
const DOI: &str = "Duplicate DOI";
const PMID: &str = "Duplicate PMID";

fn priority(reason: &str) -> u8 {
    match reason {
        DOI => 0,
        PMID => 1,
        LOCATOR => 2,
        "Check author-year disambiguation" => 3,
        "Ambiguous journal abbreviation" => 4,
        // Dictionary warnings are already localized.
        message if !message.is_ascii() => 4,
        _ => 5,
    }
}

/// Duplicate identifiers belong to the entire submission. Mark each member,
/// never change the underlying identifier or collapse separate records.
pub fn prepare(output: &mut Rendered, works: &[Reference]) {
    let mut grouped = HashMap::new();
    let mut order = HashMap::new();
    for (item, work) in works.iter().enumerate() {
        if order.contains_key(&work.id) {
            continue;
        }
        order.insert(work.id, item);
        let bib = &work.bibliography;
        let doi = bib.doi.as_deref().map(identifiers::doi);
        let pmid = bib.pmid.as_deref().map(identifiers::pmid);
        for (field, value) in [(DOI, doi.as_deref()), (PMID, pmid.as_deref())] {
            if let Some(value) = value.filter(|value| !value.is_empty()) {
                grouped
                    .entry((field, value.to_owned()))
                    .or_insert_with(Vec::new)
                    .push(work.id);
            }
        }
    }
    for ((reason, _), members) in grouped {
        if members.len() > 1 {
            output
                .warnings
                .extend(members.into_iter().map(|id| Warning {
                    id,
                    message: reason.into(),
                }));
        }
    }
    output
        .warnings
        .sort_by_key(|w| (priority(&w.message), order.get(&w.id).copied()));
}

/// Preflight diagnostics for one occurrence.
pub struct Row {
    /// Original position.
    pub item: usize,
    /// Citation key.
    pub key: String,
    /// Source title.
    pub title: String,
    /// Requested page.
    pub locator: String,
    /// Formatted entry.
    pub printed: String,
    /// All diagnostics for this work.
    pub issues: Vec<String>,
}

impl Row {
    /// Filter one occurrence by title, key and optional diagnostic.
    pub fn matches(&self, term: &str, reason: Option<&str>) -> bool {
        reason.is_none_or(|issue| self.issues.iter().any(|s| s == issue))
            && (term.is_empty()
                || self.key.to_lowercase().contains(&term.to_lowercase())
                || self.title.to_lowercase().contains(&term.to_lowercase()))
    }
}

/// Return every occurrence, with actionable issues first.
pub fn rows(works: &[Reference], pages: &[String], output: &Rendered) -> Vec<Row> {
    let printed: HashMap<_, _> = output
        .bibliography_ids
        .iter()
        .zip(&output.bibliography)
        .map(|(id, runs)| {
            (
                *id,
                runs.iter().map(|run| run.text.as_str()).collect::<String>(),
            )
        })
        .collect();
    let mut issues = HashMap::new();
    for warning in &output.warnings {
        issues
            .entry(warning.id)
            .or_insert_with(Vec::new)
            .push(warning.message.clone());
    }
    let mut rows: Vec<_> = works
        .iter()
        .enumerate()
        .map(|(item, work)| Row {
            item,
            key: work.citation_key.as_str().into(),
            title: work.bibliography.title.clone(),
            locator: pages.get(item).cloned().unwrap_or_default(),
            printed: printed.get(&work.id).cloned().unwrap_or_default(),
            issues: issues.get(&work.id).cloned().unwrap_or_default(),
        })
        .collect();
    rows.sort_by_key(|r| r.issues.first().map_or(u8::MAX, |issue| priority(issue)));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::operations::styles::model::{format, samples};
    use reference_citation::{BUILTINS, Warning};
    use reference_domain::{CitationKey, ReferenceId};
    type Test = Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn duplicate_identifiers_affect_every_related_work_and_blank_values_never_collide() -> Test {
        let mut works = samples(None)?;
        works[0].bibliography.doi = Some("HTTPS://DOI.ORG/10.0000/Example.42".into());
        works[1].bibliography.doi = Some(" doi:10.0000/example.42 ".into());
        works[2].bibliography.doi = Some("".into());
        works[3].bibliography.doi = Some("  ".into());
        works[1].bibliography.pmid = Some("0027373".into());
        works[2].bibliography.pmid = Some(" \u{ff10}027373 ".into());
        works[3].bibliography.pmid = Some("27373".into());
        let mut output = Rendered::default();
        output.warnings.push(Warning {
            id: works[3].id,
            message: "Missing year".into(),
        });
        output.warnings.push(Warning {
            id: works[4].id,
            message: LOCATOR.into(),
        });
        prepare(&mut output, &works);
        assert_eq!(output.warnings.len(), 6);
        assert_eq!(output.warnings[0].message, DOI);
        assert_eq!(
            output.warnings.last().map(|w| w.message.as_str()),
            Some("Missing year")
        );
        for (key, members) in [(DOI, [0, 1]), (PMID, [1, 2])] {
            let actual = output
                .warnings
                .iter()
                .filter(|w| w.message == key)
                .map(|w| w.id)
                .collect::<Vec<_>>();
            assert_eq!(actual, members.map(|i| works[i].id));
        }
        Ok(())
    }

    #[test]
    fn inspect_and_correct_a_locator_after_the_twentieth_previewed_reference() -> Test {
        let seed = samples(Some(0))?.remove(0);
        let mut works = Vec::new();
        for i in 1..=30 {
            let mut work = seed.clone();
            work.id = ReferenceId(i);
            work.citation_key = CitationKey::new(format!("paper{i}")).ok_or("test key")?;
            work.bibliography.title = format!("Orbit study {}", 31 - i);
            work.bibliography.doi = Some(format!("10.0000/study.{i}"));
            work.bibliography.pmid = None;
            works.push(work);
        }
        let mut pages = vec![String::new(); works.len()];
        pages[20] = "145".into();
        let mut output = format(BUILTINS[0], "", &works, &pages)?;
        // Simulate bibliography sorting independently from the citation order.
        output.bibliography.reverse();
        output.bibliography_ids.reverse();
        prepare(&mut output, &works);
        let report = rows(&works, &pages, &output);
        assert_eq!(report.len(), 30);
        let items: Vec<_> = report
            .iter()
            .filter(|row| row.matches("PAPER21", Some(LOCATOR)))
            .collect();
        assert_eq!(items.len(), 1);
        let item = items[0];
        assert_eq!(
            (item.item, item.key.as_str(), item.locator.as_str()),
            (20, "paper21", "145")
        );
        assert!(item.printed.contains("Orbit study 10"), "{}", item.printed);
        assert_eq!(item.title, works[20].bibliography.title);
        assert!(item.issues.iter().any(|s| s == LOCATOR));
        assert!(!item.matches("paper4", None));
        assert!(!item.matches("orbit study", Some(DOI)));
        assert!(item.matches("Orbit STUDY", None));
        pages[item.item].clear();
        let revised = format(BUILTINS[0], "", &works, &pages)?;
        assert!(
            !rows(&works, &pages, &revised)
                .iter()
                .any(|r| r.matches("", Some(LOCATOR)))
        );
        Ok(())
    }
}
