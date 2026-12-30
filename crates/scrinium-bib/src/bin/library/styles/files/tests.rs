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
    let path = Format::Html.path(target.clone())?;
    assert_eq!(path, target.with_extension("html"));
    assert!(Format::Html.path(target.with_extension("txt")).is_err());
    doc.save(&path, true)?;
    assert!(doc.save(&path, true).is_err());
    assert!(std::fs::read_to_string(path)?.contains(&doc.html));
    Ok(())
}

#[test]
fn save_and_print_use_the_chosen_preview_and_only_open_new_print_pages() -> TestResult {
    use reference_citation::Run;

    let dir = tempfile::tempdir()?;
    let mut catalog = Catalog::open(dir.path())?;
    let preview = Rendered {
        citations: vec![vec![Run {
            text: "Cite".into(),
            superscript: true,
            ..Run::default()
        }]],
        bibliography: vec![vec![Run {
            text: "Entry".into(),
            italic: true,
            ..Run::default()
        }]],
        hanging_indent: true,
        warnings: vec![],
        bibliography_ids: vec![reference_domain::ReferenceId(1)],
    };
    for output in [Output::Citation, Output::Bibliography] {
        let cite = output == Output::Citation;
        let rtf = dir.path().join(Format::Rtf.name(output));
        let Done::Saved(_, _, None) =
            Job::Save(rtf.clone(), output, Format::Rtf, preview.clone(), false)
                .run(&mut catalog, "")?
        else {
            return Err("RTF must not auto-open".into());
        };
        let text = std::fs::read_to_string(&rtf)?;
        assert_eq!(text.contains(r"\super Cite"), cite);
        assert_eq!(text.contains(r"\i Entry"), !cite);
        assert_eq!(text.contains(r"\fi-480"), !cite);
        let target = dir.path().join(Format::Print.name(output));
        let print = || {
            Job::Save(
                target.clone(),
                output,
                Format::Print,
                preview.clone(),
                false,
            )
        };
        let Done::Saved(_, _, Some(page)) = print().run(&mut catalog, "")? else {
            return Err("Print must open the newly saved page".into());
        };
        assert_eq!(target, page);
        let html = std::fs::read_to_string(page)?;
        assert!(html.contains("window.print()"));
        assert_eq!(html.contains("<sup>Cite</sup>"), cite);
        assert_eq!(html.contains("<em>Entry</em>"), !cite);
        assert!(print().run(&mut catalog, "").is_err());
    }
    Ok(())
}

#[test]
fn format_extensions_cannot_turn_print_into_an_executable() -> TestResult {
    let dir = tempfile::tempdir()?;
    let target = dir.path().join("-my file");
    assert_eq!(
        Format::Print.path(target.clone())?,
        target.with_extension("html")
    );
    assert_eq!(
        Format::Rtf.path(target.clone())?,
        target.with_extension("rtf")
    );
    assert!(Format::Print.path(target.with_extension("exe")).is_err());
    assert!(Format::Rtf.path(target.with_extension("html")).is_err());
    assert!(Format::Rtf.path(target.with_extension("RTF")).is_ok());
    Ok(())
}
