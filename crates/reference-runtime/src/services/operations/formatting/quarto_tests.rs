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

#[test]
fn yaml_is_relative_to_the_manuscript_and_quotes_special_characters() {
    assert_eq!(
        yaml(Path::new("review/references.json")).as_deref(),
        Some("bibliography: references.json")
    );
    assert_eq!(
        yaml(Path::new("review/notes #1.bib")).as_deref(),
        Some(r#"bibliography: "notes #1.bib""#)
    );
    assert_eq!(yaml(Path::new("")), None);
}

#[test]
fn switching_dialects_preserves_the_chosen_basename() {
    let path = Path::new("project/refs.json");
    assert_eq!(
        suggest_path(path, Format::CslJson, Format::BibTex),
        Path::new("project/refs.bib")
    );
    let other = Path::new("custom.txt");
    assert_eq!(suggest_path(other, Format::BibTex, Format::CslJson), other);
}

#[test]
fn a_manuscript_or_yaml_config_is_not_a_bibliography_suggestion() {
    for name in [
        "paper.qmd",
        "draft.docx",
        "paper.ODT",
        "_quarto.yml",
        "book.yaml",
        "draft",
        "notes.txt",
    ] {
        assert!(yaml(Path::new(name)).is_none(), "{name}");
    }
    assert_eq!(
        yaml(Path::new("dir/refs.BIB")).as_deref(),
        Some("bibliography: refs.BIB")
    );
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
fn clipboard_honors_the_library_format_and_explicit_citation_shortcuts() {
    let keys = vec!["c".into(), "a".into()];
    assert_eq!(copy_text("key", &keys[..1], false).as_deref(), Some("c"));
    assert_eq!(copy_text("at", &keys[..1], false).as_deref(), Some("@c"));
    assert_eq!(
        copy_text("quarto", &keys[..1], false).as_deref(),
        Some("[@c]")
    );
    assert_eq!(copy_text("key", &keys, false).as_deref(), Some("[@c; @a]"));
    assert_eq!(copy_text("at", &keys, false).as_deref(), Some("@c\n@a"));
    assert_eq!(copy_text("at", &keys, true).as_deref(), Some("[@c; @a]"));
    assert_eq!(copy_text("quarto", &[], true), None);
    assert!(copy_text("at", &["a".into(), "a".into()], false).is_none());
}

#[test]
fn labeled_projects_copy_setup_for_the_sibling_filter() {
    let path = Path::new("paper/refs 1.json");
    assert_eq!(
        project_yaml(path, true).as_deref(),
        Some("bibliography: \"refs 1.json\"\nfilters: [scrinium.lua]")
    );
    assert_eq!(project_yaml(path, false), yaml(path));
    assert!(project_yaml(Path::new("manuscript.docx"), true).is_none());
}

#[test]
fn choosing_a_bibliography_only_changes_unambiguous_dialects() {
    let bib = Path::new("report.BIB");
    assert_eq!(detect(bib, Format::BibLaTex), Format::BibLaTex);
    assert_eq!(detect(bib, Format::CslJson), Format::BibTex);
    assert_eq!(
        detect(Path::new("report.JSON"), Format::BibTex),
        Format::CslJson
    );
    assert_eq!(
        detect(Path::new("_quarto.yml"), Format::BibTex),
        Format::BibTex
    );
}
