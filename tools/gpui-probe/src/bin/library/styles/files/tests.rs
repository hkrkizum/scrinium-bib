use super::picker::manual_paths;
use super::*;

type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

#[test]
fn review_checks_a_whole_batch_before_confirmation() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut catalog = Catalog::open(dir.path())?;
    let id = catalog.styles()[0].id.clone();
    let local = catalog.duplicate(&id, "Personal")?;
    let changed = catalog
        .resolve(&local.id)?
        .xml
        .replace("Personal", "Revised");
    let path = dir.path().join("external.csl");
    std::fs::write(&path, changed)?;
    let plan = catalog.stage(std::slice::from_ref(&path))?;
    trial(&plan)?;
    assert_eq!(catalog.get(&local.id).ok_or("local")?.title, "Personal");
    let unusable = dir.path().join("empty.csl");
    std::fs::write(
        &unusable,
        r#"<style xmlns="http://purl.org/net/xbiblio/csl" class="in-text" version="1.0"><info><title>Empty</title><id>urn:empty</id></info><citation><layout><text variable="annote"/></layout></citation><bibliography><layout><text variable="title"/></layout></bibliography></style>"#,
    )?;
    let mixed = catalog.stage(&[path, unusable])?;
    assert!(trial(&mixed).is_err());
    assert!(catalog.get("urn:empty").is_none());
    assert_eq!(catalog.get(&local.id).ok_or("local")?.title, "Personal");
    catalog.apply(plan, true)?;
    let rollback = catalog.stage_rollback(&local.id, &local.revision)?;
    trial(&rollback)?;
    assert_eq!(catalog.get(&local.id).ok_or("local")?.title, "Revised");
    catalog.apply(rollback, true)?;
    assert_eq!(catalog.get(&local.id).ok_or("local")?.title, "Personal");
    Ok(())
}

#[test]
fn any_earlier_revision_can_be_reviewed_without_committing_it() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut catalog = Catalog::open(dir.path())?;
    let base = catalog.styles()[0].id.clone();
    let copy = catalog.duplicate(&base, "Personal")?;
    let original = catalog.resolve(&copy.id)?.xml;
    let file = dir.path().join("edited.csl");
    for name in ["Second", "Third"] {
        std::fs::write(&file, original.replace("Personal", name))?;
        catalog.apply(catalog.stage(std::slice::from_ref(&file))?, true)?;
    }
    let Done::Review(selected) =
        Job::Rollback(copy.revision.clone()).run(&mut catalog, &copy.id)?
    else {
        return Err("rollback must be reviewed".into());
    };
    assert_eq!(selected.resolve(&copy.id)?.info.title, "Personal");
    assert_eq!(catalog.resolve(&copy.id)?.info.title, "Third");
    assert!(can_delete(&catalog, &copy.id, &copy.id).is_err());
    assert!(can_delete(&catalog, &base, &copy.id).is_err());
    Ok(())
}

#[test]
fn manual_path_entry_keeps_spaces_and_multiple_imports() -> TestResult {
    let dir = tempfile::tempdir()?;
    let list = manual_paths(dir.path(), "one style.csl\nsecond.csl", true)?;
    assert_eq!(
        list,
        [
            dir.path().join("one style.csl"),
            dir.path().join("second.csl")
        ]
    );
    assert!(manual_paths(dir.path(), "one.txt\nanother.html", false).is_err());
    assert!(manual_paths(dir.path(), " ", false).is_err());
    Ok(())
}

#[test]
fn save_enforces_requested_extension_and_never_replaces_a_file() -> TestResult {
    let dir = tempfile::tempdir()?;
    let rendered = format(reference_citation::BUILTINS[1], "", &samples(None)?, &[])?;
    let target = dir.path().join("output");
    let doc = document(&rendered, Output::Bibliography)?;
    let path = output_path(target.clone(), true)?;
    assert_eq!(path, target.with_extension("html"));
    assert!(output_path(target.with_extension("txt"), true).is_err());
    doc.save(&path, true)?;
    assert!(doc.save(&path, true).is_err());
    assert!(std::fs::read_to_string(path)?.contains(&doc.html));
    Ok(())
}
