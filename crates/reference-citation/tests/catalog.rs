//! Catalog data and paths are synthetic; no bibliography or network is needed.

use std::{
    fs,
    path::{Path, PathBuf},
};

use reference_citation::{BUILTINS, LOCALES, catalog::Catalog};

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;
const PARENT: &str = "https://example.org/styles/fictional";
const CHILD: &str = "https://example.org/styles/child";

fn parent(title: &str) -> String {
    format!(
        r#"<style xmlns="http://purl.org/net/xbiblio/csl" version="1.0" class="in-text" default-locale="en-US">
    <info><title>{title}</title><title-short>FSA</title-short><id>{PARENT}</id>
    <link href="{PARENT}" rel="self"/>
    <author><name>A Fictional Editor</name></author>
    <category field="medicine"/><category citation-format="numeric"/>
    <issn>0012-345X</issn><eissn>9999-2222</eissn><updated>2025-10-01T00:00:00+00:00</updated>
    <rights license="https://creativecommons.org/licenses/by-sa/3.0/">Attribution required</rights></info>
    <!-- Keep this external edit -->
    <macro name="paper"><text variable="title"/></macro>
    <citation><layout><text variable="citation-number"/></layout></citation>
    <bibliography><layout><text macro="paper"/></layout></bibliography></style>"#
    )
}

fn child(id: &str, parent: &str) -> String {
    format!(
        r#"<style xmlns="http://purl.org/net/xbiblio/csl" version="1.0" default-locale="ja-JP">
    <info><title>Fictional Archive</title><id>{id}</id>
    <link href="{id}" rel="self"/><link href="{parent}" rel="independent-parent"/></info></style>"#
    )
}

fn file(dir: &Path, name: &str, xml: &str) -> TestResult<PathBuf> {
    let path = dir.join(name);
    fs::write(&path, xml)?;
    Ok(path)
}

fn install(dir: &Path) -> TestResult<Catalog> {
    let mut catalog = Catalog::open(dir.join("store"))?;
    let c = file(dir, "child.csl", &child(CHILD, PARENT))?;
    let p = file(dir, "parent.csl", &parent("Version 1"))?;
    let plan = catalog.stage(&[c, p])?;
    assert_eq!(plan.changes.len(), 2);
    assert!(catalog.get(PARENT).is_none());
    assert!(plan.resolve(CHILD)?.xml.contains("ja-JP"));
    catalog.apply(plan, false)?;
    Ok(catalog)
}

#[test]
fn offline_builtins_are_searchable_and_immutable() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut catalog = Catalog::open(root.path().join("store"))?;
    assert_eq!(catalog.styles().len(), BUILTINS.len());
    let apa = catalog
        .styles()
        .iter()
        .find(|s| s.matches("bluebook"))
        .ok_or("APA")?
        .clone();
    assert!(apa.builtin && apa.matches("APA"));
    assert_eq!(apa.format.as_deref(), Some("author-date"));
    let child = catalog
        .styles()
        .iter()
        .find(|s| s.matches("vancouver-nlm"))
        .ok_or("Vancouver alias")?;
    assert!(child.parent.is_some());
    assert!(catalog.resolve(&child.id)?.xml.contains("<citation"));
    let source = catalog.resolve(&apa.id)?.xml;
    let unchanged = file(root.path(), "copy.csl", &source)?;
    assert!(catalog.stage(&[unchanged])?.changes.is_empty());
    let edited = file(
        root.path(),
        "edit.csl",
        &source.replace("APA Style", "Modified Style"),
    )?;
    assert!(catalog.stage(&[edited]).is_err());
    assert!(catalog.delete(&apa.id, &[]).is_err());
    Ok(())
}

#[test]
fn batch_is_order_independent_and_missing_dependencies_are_actionable() -> TestResult {
    let root = tempfile::tempdir()?;
    let c = file(root.path(), "child.csl", &child(CHILD, PARENT))?;
    let catalog = Catalog::open(root.path().join("store"))?;
    let error = catalog.stage(&[c]).err().ok_or("accepted missing parent")?;
    assert!(error.to_string().contains(PARENT));
    let mut catalog = install(root.path())?;
    let info = catalog.get(PARENT).ok_or("parent")?;
    assert!(info.matches("0012345x") && info.matches("FSA") && info.matches("9999-2222"));
    assert_eq!(info.fields, ["medicine"]);
    assert_eq!(
        catalog.get(CHILD).ok_or("child")?.format.as_deref(),
        Some("numeric")
    );
    assert!(catalog.delete(PARENT, &[]).is_err());
    assert!(catalog.delete(CHILD, &[CHILD.to_owned()]).is_err());
    catalog.delete(CHILD, &[])?;
    catalog.delete(PARENT, &[])?;
    assert!(
        Catalog::open(root.path().join("store"))?
            .get(PARENT)
            .is_none()
    );
    Ok(())
}

#[test]
fn conflicts_need_confirmation_and_a_previous_revision_restores_child_output() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut catalog = install(root.path())?;
    let old = catalog.resolve(CHILD)?;
    let changed = file(root.path(), "parent.csl", &parent("Version 2"))?;
    let plan = catalog.stage(std::slice::from_ref(&changed))?;
    let update = plan.changes.first().ok_or("change")?;
    assert_eq!(
        update.previous.as_ref().ok_or("previous")?.title,
        "Version 1"
    );
    assert_eq!(update.children, [CHILD]);
    assert_eq!(update.next.title, "Version 2");
    assert!(catalog.apply(plan.clone(), false).is_err());
    assert_eq!(
        Catalog::open(root.path().join("store"))?.resolve(CHILD)?,
        old
    );
    fs::write(&changed, "unreviewed")?;
    catalog.apply(plan, true)?;
    let mut reopened = Catalog::open(root.path().join("store"))?;
    assert_ne!(reopened.resolve(CHILD)?.revision, old.revision);
    assert_eq!(reopened.get(PARENT).ok_or("parent")?.title, "Version 2");
    let prior = reopened.history(PARENT)?;
    assert_eq!(prior.len(), 1);
    reopened.rollback(PARENT, &prior[0].revision)?;
    assert_eq!(reopened.resolve(CHILD)?, old);
    assert_eq!(reopened.history(PARENT)?[0].title, "Version 2");
    Ok(())
}

#[test]
fn rejects_malformed_batches_duplicates_stale_writers_and_cycles() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut catalog = install(root.path())?;
    let second = file(root.path(), "second.csl", &parent("Version 2"))?;
    let other = file(root.path(), "other.csl", &parent("Version 3"))?;
    let bad = file(root.path(), "bad.csl", "<style/>")?;
    assert!(catalog.stage(&[second.clone(), bad]).is_err());
    assert!(catalog.stage(&[second.clone(), other.clone()]).is_err());
    let looped = file(root.path(), "loop.csl", &child(PARENT, CHILD))?;
    assert!(catalog.stage(&[looped]).is_err());
    let stale = catalog.stage(&[second])?;
    let mut newer = Catalog::open(root.path().join("store"))?;
    newer.apply(newer.stage(&[other])?, true)?;
    assert!(catalog.apply(stale, true).is_err());
    assert_eq!(
        Catalog::open(root.path().join("store"))?
            .get(PARENT)
            .ok_or("parent")?
            .title,
        "Version 3"
    );
    Ok(())
}

#[test]
fn duplicate_child_is_independent_and_preserves_format_locale_and_attribution() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut catalog = install(root.path())?;
    let own = catalog.duplicate(CHILD, "New & <Personal>")?;
    assert!(!own.builtin && own.parent.is_none());
    assert_eq!(own.title, "New & <Personal>");
    assert_ne!(own.id, CHILD);
    assert_eq!(own.locale.as_deref(), Some("ja-JP"));
    let xml = catalog.resolve(&own.id)?.xml;
    for expected in [
        "A Fictional Editor",
        "Attribution required",
        "Keep this external edit",
        "macro name=\"paper\"",
        "New &amp; &lt;Personal&gt;",
        own.id.as_str(),
    ] {
        assert!(xml.contains(expected), "{expected}");
    }
    assert!(!xml.contains("independent-parent"));
    assert!(catalog.duplicate(CHILD, "Fictional Archive").is_err());
    catalog.delete(CHILD, &[])?;
    catalog.delete(PARENT, &[])?;
    assert_eq!(catalog.resolve(&own.id)?.xml, xml);
    Ok(())
}

#[test]
fn export_is_portable_reimportable_and_never_overwrites() -> TestResult {
    let root = tempfile::tempdir()?;
    let catalog = install(root.path())?;
    let target = root.path().join("package");
    let file = catalog.export(CHILD, &target)?;
    assert_eq!(fs::read_to_string(&file)?, child(CHILD, PARENT));
    assert_eq!(
        fs::read_to_string(target.join("parent.csl"))?,
        parent("Version 1")
    );
    let provenance: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(target.join("provenance.json"))?)?;
    assert_eq!(provenance["style"]["id"], CHILD);
    assert_eq!(provenance["parent"]["id"], PARENT);
    assert_eq!(
        provenance["effectiveRevision"],
        catalog.resolve(CHILD)?.revision
    );
    let independent = root.path().join("independent");
    catalog.export(PARENT, &independent)?;
    assert!(!independent.join("parent.csl").exists());
    let provenance: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(independent.join("provenance.json"))?)?;
    assert!(provenance["parent"].is_null());
    assert_eq!(
        provenance["effectiveRevision"],
        catalog.resolve(PARENT)?.revision
    );
    for (locale, xml) in LOCALES {
        assert_eq!(
            fs::read_to_string(target.join(format!("locales-{locale}.xml")))?,
            *xml
        );
    }
    assert!(catalog.export(PARENT, &target).is_err());
    let mut fresh = Catalog::open(root.path().join("fresh"))?;
    fresh.apply(fresh.stage(&[file, target.join("parent.csl")])?, false)?;
    assert_eq!(fresh.resolve(CHILD)?, catalog.resolve(CHILD)?);
    Ok(())
}

#[test]
fn stale_dependencies_and_damaged_originals_are_never_published_or_exported() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut catalog = install(root.path())?;
    let proposed = child(CHILD, PARENT).replace("Fictional Archive", "Changed");
    let update = catalog.stage(&[file(root.path(), "review.csl", &proposed)?])?;
    let revision = &catalog.get(PARENT).ok_or("parent")?.revision;
    let original = root.path().join("store").join(format!("{revision}.csl"));
    fs::write(&original, "damaged")?;
    assert!(catalog.resolve(CHILD).is_err());
    let destination = root.path().join("not-exported");
    assert!(catalog.export(CHILD, &destination).is_err());
    assert!(!destination.exists());
    assert!(catalog.apply(update, true).is_err());
    assert_eq!(
        catalog.get(CHILD).ok_or("child")?.title,
        "Fictional Archive"
    );
    Ok(())
}

#[test]
fn imports_only_regular_csl_sources_and_deletes_only_managed_copies() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut catalog = install(root.path())?;
    let wrong = file(root.path(), "wrong.xml", &parent("Another"))?;
    assert!(catalog.stage(&[wrong]).is_err());
    #[cfg(unix)]
    {
        let link = root.path().join("style-link.csl");
        std::os::unix::fs::symlink(root.path().join("parent.csl"), &link)?;
        assert!(catalog.stage(&[link]).is_err());
    }
    let revision = &catalog.get(CHILD).ok_or("child")?.revision;
    let installed = root.path().join("store").join(format!("{revision}.csl"));
    catalog.delete(CHILD, &[])?;
    assert!(root.path().join("child.csl").exists());
    assert!(!installed.exists());
    Ok(())
}

#[test]
fn a_child_of_a_locale_neutral_builtin_overrides_locale_on_clone() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut catalog = Catalog::open(root.path().join("store"))?;
    let original = file(
        root.path(),
        "journal.csl",
        &child(CHILD, "http://www.zotero.org/styles/nlm-citation-sequence"),
    )?;
    catalog.apply(catalog.stage(&[original])?, false)?;
    let copy = catalog.duplicate(CHILD, "Local journal")?;
    assert_eq!(copy.locale.as_deref(), Some("ja-JP"));
    assert!(
        catalog
            .resolve(&copy.id)?
            .xml
            .contains("default-locale=\"ja-JP\"")
    );
    Ok(())
}

#[test]
fn personal_draft_from_a_dependent_style_is_independent_and_unsaved() -> TestResult {
    let root = tempfile::tempdir()?;
    let catalog = install(root.path())?;
    let before = catalog.styles().to_vec();
    let source = catalog.resolve(CHILD)?;
    let draft = catalog.draft(CHILD, "Personal & Fictional")?;
    assert!(reference_citation::catalog::is_personal_id(&draft.info.id));
    assert_eq!(draft.info.title, "Personal & Fictional");
    assert!(!draft.info.builtin && draft.info.parent.is_none());
    assert_eq!(draft.info.locale.as_deref(), Some("ja-JP"));
    assert_eq!(draft.revision, draft.info.revision);
    for credit in [CHILD, PARENT, "A Fictional Editor", "Attribution required"] {
        assert!(draft.xml.contains(credit));
    }
    let preview = catalog.stage_edit(&draft.xml)?;
    assert_eq!(preview.resolve(&draft.info.id)?, draft);
    drop(preview);
    assert_eq!(catalog.resolve(CHILD)?, source);
    assert_eq!(catalog.styles(), before);
    assert_eq!(Catalog::open(root.path().join("store"))?.styles(), before);
    Ok(())
}

#[test]
fn personal_edit_can_be_cancelled_confirmed_and_rolled_back() -> TestResult {
    let root = tempfile::tempdir()?;
    let mut catalog = install(root.path())?;
    let draft = catalog.draft(PARENT, "My Style")?;
    let id = &draft.info.id;
    let edited = draft
        .xml
        .replace("<layout>", "<layout prefix='(' suffix=')'>");
    let new = catalog.stage_edit(&edited)?;
    assert!(new.changes[0].previous.is_none());
    assert_eq!(new.resolve(id)?.xml, edited);
    catalog.apply(new, false)?;
    assert!(catalog.stage_edit(&edited)?.changes.is_empty());
    let current = catalog.resolve(id)?;
    let second = catalog.stage_edit(&draft.xml)?;
    assert_eq!(second.changes[0].previous.as_ref(), Some(&current.info));
    assert!(!second.resolve(id)?.xml.contains("prefix='('"));
    assert!(catalog.apply(second.clone(), false).is_err());
    assert_eq!(catalog.resolve(id)?, current);
    let stale = second.clone();
    catalog.apply(second, true)?;
    assert!(catalog.apply(stale, true).is_err());
    assert_eq!(catalog.resolve(id)?, draft);
    catalog.rollback(id, &current.revision)?;
    assert_eq!(catalog.resolve(id)?, current);
    assert_eq!(catalog.resolve(PARENT)?.xml, parent("Version 1"));
    Ok(())
}

#[test]
fn personal_edits_and_public_downloads_have_distinct_identity_rules() -> TestResult {
    let root = tempfile::tempdir()?;
    let catalog = Catalog::open(root.path().join("unsaved"))?;
    let original = catalog.styles().first().ok_or("built-in")?;
    let draft = catalog.draft(&original.id, "New personal style")?;
    assert!(catalog.stage_edit(BUILTINS[0]).is_err());
    assert!(catalog.stage_edit(&parent("Public")).is_err());
    assert!(
        catalog
            .stage_edit(&child(&draft.info.id, &original.id))
            .is_err()
    );
    assert!(catalog.stage_xml(&[draft.xml]).is_err());
    assert!(
        catalog
            .stage_xml(&[BUILTINS[0].replace("<title>", "<title>Edited")])
            .is_err()
    );
    assert!(catalog.stage_xml(&[]).is_err());
    assert!(catalog.stage_xml(&vec![parent("Version"); 129]).is_err());
    assert!(
        catalog
            .stage_xml(&[parent("Version"), "<style/>".into()])
            .is_err()
    );
    assert!(!root.path().join("unsaved").exists());
    Ok(())
}

#[test]
fn public_xml_batches_share_file_import_review_and_version_rules() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut catalog = Catalog::open(dir.path())?;
    let batch = [
        child(CHILD, PARENT),
        parent("Downloaded"),
        parent("Downloaded"),
    ];
    let staged = catalog.stage_xml(&batch)?;
    assert_eq!(staged.changes.len(), 2);
    assert!(staged.resolve(CHILD)?.xml.contains("Downloaded"));
    assert!(catalog.get(CHILD).is_none());
    catalog.apply(staged, false)?;
    assert!(catalog.stage_xml(&batch)?.changes.is_empty());
    let changed = catalog.stage_xml(&[parent("Updated")])?;
    assert_eq!(changed.changes[0].children, [CHILD]);
    assert!(catalog.apply(changed.clone(), false).is_err());
    catalog.apply(changed, true)?;
    assert!(catalog.resolve(CHILD)?.xml.contains("Updated"));
    Ok(())
}
