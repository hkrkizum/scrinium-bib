use super::*;
use crate::ui::styles::model::samples;

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn preflight_preserves_keys_and_reports_every_unresolved_item() -> Test {
    let mut works = samples(Some(0))?;
    works.push(works[0].clone());
    let export = quarto::prepare(&works)?;
    let summary = report(&works, &export);
    assert!(summary.contains(&format!("@{}", works[0].citation_key.as_str())));
    assert!(summary.contains(label("Duplicate Quarto key")));
    assert!(summary.contains(label("Duplicate reference")));
    assert!(!summary.contains("Duplicate Quarto key"));
    for message in [
        "Invalid Quarto key",
        "Missing title",
        "Invalid DOI",
        "Conflicting DOI URL",
        "BibTeX article number extension",
        "BibLaTeX article number compatibility",
        "Omitted fields: abstract",
        "Multiple values: language",
    ] {
        assert_ne!(text::warning(message), message);
    }
    assert!(text::warning("Omitted fields: abstract").contains("abstract"));
    Ok(())
}

#[test]
fn switching_format_changes_only_the_previous_extension() -> Test {
    let dir = tempfile::tempdir()?;
    let json = dir.path().join("other.name.JSON");
    let bib = dir.path().join("other.name.bib");
    let wrong = dir.path().join("wrong.txt");
    for fmt in [Format::BibLaTex, Format::BibTex] {
        assert_eq!(suggest_path(&json, Format::CslJson, fmt), bib);
        assert_eq!(suggest_path(&wrong, Format::CslJson, fmt), wrong);
        assert_eq!(
            suggest_path(&bib, fmt, Format::CslJson),
            json.with_extension("json")
        );
    }
    Ok(())
}

#[test]
fn legacy_key_preview_explains_the_exported_alias() -> Test {
    let mut works = samples(Some(0))?;
    let original = "\u{5c71}\u{7530}2024";
    works[0].citation_key = reference_domain::CitationKey::new(original).ok_or("key")?;
    let export = quarto::prepare(&works)?;
    let summary = report(&works, &export);
    assert!(summary.contains(&format!("@{original} -> @q266d8055c0b1dd795")));
    assert!(!summary.contains("Quarto key alias"));
    Ok(())
}
