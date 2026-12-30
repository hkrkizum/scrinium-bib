//! Document-wide CSL keeps citation sites, locators and bibliography in sync.
#[path = "../../../tests/fixtures/references.rs"]
mod references;

use reference_citation::{BUILTINS, Cite, RichText, document, document::Site, engine};
use reference_domain::{CitationKey, Reference, ReferenceId};
use references::{TestResult, fixtures};

fn works() -> TestResult<Vec<Reference>> {
    let mut sources = vec![];
    for (i, sample) in fixtures()?.into_iter().enumerate() {
        sources.push(Reference {
            id: ReferenceId(i64::try_from(i)? + 1),
            bibliography: sample.bibliography(),
            citation_key: CitationKey::new(sample.id).ok_or("invalid key")?,
        });
    }
    // A stale source with the same public metadata but a different identity.
    sources[2].bibliography = sources[0].bibliography.clone();
    Ok(sources)
}

fn site(id: u64, work: i64) -> Site {
    Site {
        id,
        items: vec![Cite {
            id: ReferenceId(work),
            page: None,
        }],
        suppress_author: false,
        prefix: String::new(),
        suffix: String::new(),
    }
}

fn plain(runs: &RichText) -> String {
    runs.iter().map(|run| run.text.as_str()).collect()
}

#[test]
fn author_suppression_is_local_to_single_work_apa_sites() -> TestResult {
    let sources = works()?;
    let mut sites = [site(8, 1), site(1, 1), site(5, 1)];
    sites[1].suppress_author = true;
    let apa = BUILTINS[1];
    assert!(engine::supports_author_suppression(apa, 1));
    assert!(!engine::supports_author_suppression(apa, 0));
    assert!(!engine::supports_author_suppression(&format!("{apa} "), 1));
    let layout = document::render(apa, "en-US", &sources, &sites)?;
    assert_eq!(plain(&layout.citations[1].1), "(2024)");
    assert_ne!(layout.citations[0].1, layout.citations[1].1);
    assert_eq!(layout.citations[0].1, layout.citations[2].1);
    assert_eq!(layout.bibliography.len(), 1);

    assert!(!engine::supports_author_suppression(BUILTINS[0], 1));
    assert!(document::render(BUILTINS[0], "", &sources, &sites).is_err());
    sites[1].items.push(Cite {
        id: ReferenceId(2),
        page: None,
    });
    assert!(!engine::supports_author_suppression(apa, 2));
    assert!(document::render(apa, "", &sources, &sites).is_err());
    Ok(())
}

#[test]
fn repeated_works_have_distinct_sites_and_ignore_uncited_twins() -> TestResult {
    let sources = works()?;
    let mut sites = [site(4, 1), site(1, 2), site(9, 1)];
    let layout = document::render(BUILTINS[0], "en-US", &sources, &sites)?;
    assert_eq!(
        layout
            .citations
            .iter()
            .map(|(id, _)| *id)
            .collect::<Vec<_>>(),
        [4, 1, 9]
    );
    assert_eq!(layout.citations[0].1, layout.citations[2].1);
    assert_ne!(layout.citations[0].1, layout.citations[1].1);
    assert_eq!(
        layout
            .bibliography
            .iter()
            .map(|(id, _)| id.0)
            .collect::<Vec<_>>(),
        [1, 2]
    );
    sites.swap(0, 1);
    let moved = document::render(BUILTINS[0], "en-US", &sources, &sites)?;
    assert_eq!(moved.citations[0].0, 1);
    assert_eq!(moved.bibliography[0].0, ReferenceId(2));
    assert_eq!(moved.citations[0].1, layout.citations[0].1);
    let removed = document::render(BUILTINS[0], "en-US", &sources, &sites[1..])?;
    assert_eq!(removed.bibliography.len(), 1);
    assert_eq!(removed.citations.len(), 2);
    Ok(())
}

#[test]
fn a_site_owns_its_affixes_and_locators_even_in_a_group() -> TestResult {
    let sources = works()?;
    let mut sites = [site(7, 1), site(11, 1)];
    sites[0].prefix = "see ".into();
    sites[0].suffix = " here".into();
    sites[0].items[0].page = Some("219".into());
    sites[1].items.push(Cite {
        id: ReferenceId(2),
        page: None,
    });
    let layout = document::render(BUILTINS[1], "en-US", &sources, &sites)?;
    let first = plain(&layout.citations[0].1);
    let second = plain(&layout.citations[1].1);
    assert!(first.starts_with("see ") && first.contains("219") && first.ends_with(" here"));
    assert!(!second.contains("see ") && !second.contains("219") && !second.contains(" here"));
    assert_eq!(layout.bibliography.len(), 2);
    Ok(())
}

#[test]
fn reject_ambiguous_targets_and_unresolved_works_before_publishing() -> TestResult {
    let mut sources = works()?;
    let mut duplicate = site(1, 1);
    duplicate.items.push(duplicate.items[0].clone());
    let mut empty = site(1, 1);
    empty.items.clear();
    for sites in [
        vec![site(0, 1)],
        vec![site(1, 1), site(1, 2)],
        vec![duplicate],
        vec![empty],
        vec![site(1, 4)],
    ] {
        assert!(document::render(BUILTINS[0], "", &sources, &sites).is_err());
    }
    sources[2].id = ReferenceId(1);
    assert!(document::render(BUILTINS[0], "", &sources, &[site(2, 1)]).is_err());
    Ok(())
}

#[test]
fn style_switch_respects_group_locators_and_emphasis() -> TestResult {
    let sources = works()?;
    let mut sites = [site(3, 1), site(1, 1)];
    sites[0].items[0].page = Some("12".into());
    sites[0].items.push(Cite {
        id: ReferenceId(2),
        page: None,
    });
    sites[1].items[0].page = Some("56".into());
    let render = |style: usize, groups: &[Site]| {
        document::render(BUILTINS[style], "en-US", &sources, groups)
    };
    let apa = render(1, &sites)?;
    let first = plain(&apa.citations[0].1);
    let second = plain(&apa.citations[1].1);
    assert!(first.contains("12") && !first.contains("56"));
    assert!(second.contains("56") && !second.contains("12"));
    let entries = &apa.bibliography;
    assert!(
        entries
            .iter()
            .any(|(_, text)| plain(text).contains("2024a"))
    );
    assert!(
        entries
            .iter()
            .any(|(_, text)| plain(text).contains("2024b"))
    );
    assert!(
        entries
            .iter()
            .any(|(_, text)| text.iter().any(|r| r.italic))
    );
    assert!(matches!(
        render(0, &sites),
        Err(document::Error::HiddenPage)
    ));

    sites[0].items[0].page = None;
    sites[1].items[0].page = None;
    assert!(render(2, &sites)?.citations[1].1[0].superscript);
    let nlm = render(0, &sites)?;
    assert_eq!(plain(&nlm.citations[1].1), "(1)");
    assert_eq!(nlm.bibliography.len(), 2);
    Ok(())
}
