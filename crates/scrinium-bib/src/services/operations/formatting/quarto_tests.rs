use super::*;
use crate::services::samples::samples;

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_conflicting_repeat_is_never_silently_dropped() -> Test {
    let mut works = samples(Some(0))?;
    works.push(works[0].clone());
    works[1].bibliography.title = "Edited".into();
    assert!(Bibliography::prepare(works).is_err());
    Ok(())
}

#[test]
fn failure_to_track_is_a_saved_file_and_never_retries_publication() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    crate::services::research::samples::seed(&db)?;
    let works = crate::services::research::records(&db, &[reference_domain::ReferenceId(1)])
        .map_err(|_| "missing work")?;
    let file = dir.path().join("references.json");
    let review = Bibliography::prepare(works)?;
    let stale = Source::Fixed(Vec::new());
    assert_eq!(
        review.publish(&db, &file, Some(stale))?,
        Published::TrackingFailed
    );
    let saved = std::fs::read(&file)?;
    assert!(!saved.is_empty());
    assert_eq!(review.publish(&db, &file, None), Err("quarto-exists"));
    assert_eq!(std::fs::read(&file)?, saved);
    Ok(())
}

#[test]
fn paths_must_identify_a_fresh_absolute_json_file() -> Test {
    let dir = tempfile::tempdir()?;
    let good = dir.path().join("references.json");
    assert_eq!(destination(&good, Format::CslJson)?, good);
    std::fs::write(&good, "existing")?;
    assert_eq!(destination(&good, Format::CslJson), Err("quarto-exists"));
    assert_eq!(
        destination(Path::new("references.json"), Format::CslJson),
        Err("quarto-path")
    );
    assert_eq!(
        destination(&dir.path().join("data.csl"), Format::CslJson),
        Err("quarto-path")
    );
    Ok(())
}

#[test]
fn repeated_manuscript_citations_are_exported_once_in_first_occurrence_order() -> Test {
    let mut works = samples(None)?;
    let original = works.clone();
    works.insert(1, works[0].clone());
    works.push(works[0].clone());
    assert_eq!(Bibliography::prepare(works)?.works(), original);
    Ok(())
}

#[test]
fn bib_formats_do_not_accept_the_json_suffix() -> Test {
    let dir = tempfile::tempdir()?;
    let json = dir.path().join("other.name.JSON");
    let bib = dir.path().join("other.name.bib");
    for fmt in [Format::BibLaTex, Format::BibTex] {
        assert_eq!(destination(&json, fmt), Err("quarto-bib-path"));
        assert_eq!(destination(&bib, fmt)?, bib);
    }
    assert_eq!(destination(&bib, Format::CslJson), Err("quarto-path"));
    Ok(())
}
