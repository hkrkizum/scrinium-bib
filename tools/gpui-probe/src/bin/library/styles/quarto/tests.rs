use super::*;
use crate::styles::model::samples;

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn paths_must_identify_a_fresh_absolute_json_file() -> Test {
    let dir = tempfile::tempdir()?;
    let good = dir.path().join("references.json");
    assert_eq!(destination(&good)?, good);
    std::fs::write(&good, "existing")?;
    assert_eq!(destination(&good), Err("quarto-exists"));
    assert_eq!(
        destination(Path::new("references.json")),
        Err("quarto-path")
    );
    assert_eq!(
        destination(&dir.path().join("data.csl")),
        Err("quarto-path")
    );
    Ok(())
}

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
        "Omitted fields: abstract",
        "Multiple values: language",
    ] {
        assert_ne!(text::warning(message), message);
    }
    assert!(text::warning("Omitted fields: abstract").contains("abstract"));
    Ok(())
}
