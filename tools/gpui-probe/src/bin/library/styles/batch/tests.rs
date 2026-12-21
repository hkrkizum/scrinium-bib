use super::*;
use crate::styles::model::samples;
use reference_application::{Library, PdfFilter, SearchSort};

type TestResult = Result<(), Box<dyn std::error::Error>>;

fn active() -> Query {
    Query {
        field: SearchField::Title,
        term: "orbit".into(),
        scope: Scope::All,
        pdf: PdfFilter::Without,
        sort: SearchSort::Title,
        offset: 50,
        limit: 1,
        generation: 4,
    }
}

#[test]
fn collection_replaces_scope_but_preserves_text_order_and_pdf_without_pagination() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let mut work = samples(None)?.remove(0).bibliography;
    let mut add = |title: &str, key| {
        work.title = title.into();
        library.register(key, &work)
    };
    let a = add("Orbit two", "One")?;
    let b = add("Orbit one", "Two")?;
    let c = add("Moon river", "Three")?;
    let d = add("Orbit three", "Four")?;
    let group = library.create_label(LabelKind::Collection, "Draft")?;
    let tag = library.create_label(LabelKind::Tag, "Draft")?;
    library.set_membership(group.id, &[a, b, c], true)?;
    library.set_membership(tag.id, &[d], true)?;
    let mut query = active();
    query.scope = Scope::Label(tag.id);
    let target = Target::Collection(group.clone());
    assert_eq!(target.read(&db, &query, Some(&tag), 2)?, [b, a]);
    assert_eq!(target.read(&db, &query, Some(&tag), 1), Err("batch-limit"));
    assert_eq!(query.scope, Scope::Label(tag.id));
    assert_eq!((query.offset, query.limit), (50, 1));
    query.pdf = PdfFilter::With;
    assert_eq!(
        target.read(&db, &query, Some(&tag), LIMIT),
        Err("batch-empty")
    );
    library.rename_label(&group, "Other")?;
    assert_eq!(
        target.read(&db, &query, Some(&tag), LIMIT),
        Err("batch-changed")
    );
    Ok(())
}

#[test]
fn saved_expression_replaces_text_keeps_scope_and_rejects_changes_or_bad_filters() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let mut work = samples(None)?.remove(0).bibliography;
    work.title = "Moon".into();
    let a = library.register("One", &work)?;
    library.register("Two", &work)?;
    let tag = library.create_label(LabelKind::Tag, "Here")?;
    library.set_membership(tag.id, &[a], true)?;
    let expression = "(title:Moon OR title:Stars)\nAND NOT key:Other";
    config::update_library(&db, |prefs| {
        prefs.searches.insert("Lights".into(), expression.into());
        prefs.searches.insert("Bad".into(), "year:never".into());
        Ok(())
    })?;
    let mut query = active();
    query.scope = Scope::Label(tag.id);
    let saved = Target::Saved("Lights".into(), expression.into());
    assert_eq!(saved.read(&db, &query, Some(&tag), LIMIT)?, [a]);
    assert_eq!(saved.read(&db, &query, None, LIMIT), Err("batch-changed"));
    assert_eq!(query.term, "orbit");
    let invalid = Target::Saved("Bad".into(), "year:never".into());
    assert_eq!(
        invalid.read(&db, &query, Some(&tag), LIMIT),
        Err("batch-invalid")
    );
    config::update_library(&db, |prefs| {
        prefs.searches.insert("Lights".into(), "title:Sky".into());
        Ok(())
    })?;
    assert_eq!(
        saved.read(&db, &query, Some(&tag), LIMIT),
        Err("batch-changed")
    );
    Ok(())
}

#[test]
fn frozen_batch_survives_sort_and_membership_changes_without_using_current_picks() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = samples(Some(0))?.remove(0).bibliography;
    work.title = "Orbit A".into();
    let a = library.register("A", &work)?;
    work.title = "Orbit B".into();
    let b = library.register("B", &work)?;
    work.title = "Orbit C".into();
    let c = library.register("C", &work)?;
    work.title = "Other".into();
    let other = library.register("NotInBatch", &work)?;
    let group = library.create_label(LabelKind::Collection, "Manuscript")?;
    library.set_membership(group.id, &[a, b, other], true)?;
    let mut current = active();
    let source = Source {
        target: Target::Collection(group.clone()),
        query: current.clone(),
        scope: None,
    };
    let original = source.load(&path, &[a, b])?;
    let previous = [original[1].clone(), original[0].clone()];
    current.term = "Other".into();
    library.set_membership(group.id, &[c], true)?;
    library.set_membership(group.id, &[b], false)?;
    // An initial picker selection may not change under the user's feet.
    assert_eq!(source.load(&path, &[a, b]), Err("batch-changed"));
    let updated = source.load(&path, &[])?;
    let manuscript =
        crate::styles::manuscript::reconcile(&previous, &["".into(), "145".into()], 1, updated)?;
    assert_eq!(
        manuscript.works.iter().map(|w| w.id).collect::<Vec<_>>(),
        [a, c]
    );
    assert_eq!(manuscript.pages, ["145", ""]);
    assert_eq!(manuscript.added, ["C"]);
    assert_eq!(manuscript.removed, ["B"]);
    library.rename_label(&group, "Changed")?;
    assert_eq!(source.load(&path, &[]), Err("batch-changed"));
    Ok(())
}
