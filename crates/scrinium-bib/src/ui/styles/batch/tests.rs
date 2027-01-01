use super::*;
use crate::services::operations::fixtures::SqliteStore;
use crate::ui::saved_views::ViewLayout as _;
use crate::ui::styles::model::samples;
use crate::{
    contracts::SearchField,
    policy::{Origin, SavedView},
};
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
    let saved = Target::Saved("Lights".into(), expression.into(), None);
    assert_eq!(saved.read(&db, &query, Some(&tag), LIMIT)?, [a]);
    assert_eq!(saved.read(&db, &query, None, LIMIT), Err("batch-changed"));
    assert_eq!(query.term, "orbit");
    let invalid = Target::Saved("Bad".into(), "year:never".into(), None);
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
    let manuscript = crate::ui::styles::manuscript::reconcile(
        &previous,
        &["".into(), "145".into()],
        1,
        updated,
    )?;
    assert_eq!(
        manuscript.works.iter().map(|w| w.id).collect::<Vec<_>>(),
        [a, c]
    );
    assert_eq!(manuscript.pages, ["145", ""]);
    let registered = library.list()?;
    let public_id = |id| {
        registered
            .iter()
            .find(|work| work.id == id)
            .and_then(|work| work.citation_key.public_id())
            .ok_or("missing public ID")
    };
    assert_eq!(manuscript.added, [public_id(c)?]);
    assert_eq!(manuscript.removed, [public_id(b)?]);
    library.rename_label(&group, "Changed")?;
    assert_eq!(source.load(&path, &[]), Err("batch-changed"));
    Ok(())
}

#[test]
fn a_view_batch_uses_its_own_filters_and_live_ids_follow_new_members_and_renames() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = samples(None)?.remove(0).bibliography;
    work.title = "Orbit Z".into();
    let first = library.register("First", &work)?;
    let other = library.register("Other", &work)?;
    let group = library.create_label(LabelKind::Collection, "Project")?;
    library.set_membership(group.id, &[first], true)?;
    let mut original = active();
    original.scope = Scope::Label(group.id);
    let saved = SavedView::capture(
        &original,
        std::slice::from_ref(&group),
        &crate::ui::layout::Layout::load(&path),
    )?;
    config::update_library(&path, |cfg| {
        cfg.views.insert("One".into(), saved.clone());
        Ok(())
    })?;
    let mut changed = active();
    changed.pdf = PdfFilter::With;
    changed.term = "Different".into();
    let mut bound = Target::View("One".into(), saved, None);
    bound.bind(&path)?;
    let source = Source {
        target: bound,
        query: changed,
        scope: None,
    };
    assert_eq!(source.load(&path, &[first])?[0].id, first);
    let origin = source.origin().ok_or("origin")?;
    let reopened: Origin = toml::from_str(&toml::to_string(&origin)?)?;
    assert_eq!(reopened.name(), "One");
    library.rename_label(&group, "Renamed")?;
    work.title = "Orbit A".into();
    let second = library.register("Second", &work)?;
    library.set_membership(group.id, &[second], true)?;
    assert_eq!(live_ids(&path, &reopened)?, [second, first]);
    assert!(source.load(&path, &[first]).is_err());
    library.set_membership(group.id, &[first, second], false)?;
    assert!(live_ids(&path, &reopened)?.is_empty());
    config::update_library(&path, |cfg| {
        cfg.views.remove("One");
        cfg.view_ids.remove("One");
        Ok(())
    })?;
    assert_eq!(live_ids(&path, &reopened), Err("batch-changed"));
    assert!(source.load(&path, &[other]).is_err());
    Ok(())
}

#[test]
fn manuscript_origins_preserve_collection_query_and_search_scope() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = samples(None)?.remove(0).bibliography;
    work.title = "Orbit Z".into();
    let first = library.register("First", &work)?;
    work.title = "Moon".into();
    let second = library.register("Second", &work)?;
    library.register("Outside", &work)?;
    let group = library.create_label(LabelKind::Collection, "Project")?;
    library.set_membership(group.id, &[first, second], true)?;
    let collection = Source {
        target: Target::Collection(group.clone()),
        query: active(),
        scope: None,
    };
    let origin = collection.origin().ok_or("missing origin")?;
    let origin: Origin = toml::from_str(&toml::to_string(&origin)?)?;
    assert!(origin.valid());
    assert_eq!(origin.name(), "Project");
    library.rename_label(&group, "Renamed")?;
    assert_eq!(live_ids(&path, &origin)?, [first]);
    let mut query = active();
    query.scope = Scope::Label(group.id);
    config::update_library(&path, |cfg| {
        cfg.searches.insert("Light".into(), "title:Orbit".into());
        Ok(())
    })?;
    let mut bound = Target::Saved("Light".into(), "title:Orbit".into(), None);
    bound.bind(&path)?;
    let search = Source {
        target: bound,
        query,
        scope: Some(group),
    };
    let origin = search.origin().ok_or("missing origin")?;
    let origin: Origin = toml::from_str(&toml::to_string(&origin)?)?;
    assert!(origin.valid());
    config::update_library(&path, |cfg| {
        cfg.searches.insert("Light".into(), "title:Moon".into());
        Ok(())
    })?;
    assert_eq!(live_ids(&path, &origin)?, [second]);
    Ok(())
}

#[test]
fn renamed_search_or_view_does_not_follow_the_old_name_or_a_same_value_replacement() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = samples(None)?.remove(0).bibliography;
    work.title = "Orbit".into();
    let first = library.register("First", &work)?;
    work.title = "Moon".into();
    let second = library.register("Second", &work)?;
    let view = crate::ui::saved_views::test_view();
    config::update_library(&path, |cfg| {
        cfg.views.insert("A".into(), view.clone());
        cfg.searches.insert("A".into(), "title:Orbit".into());
        Ok(())
    })?;
    let mut origins = Vec::new();
    let (searches, views) = targets(&config::library(&path)?);
    for mut target in searches.into_iter().chain(views) {
        target.bind(&path)?;
        let source = Source {
            target,
            query: active(),
            scope: None,
        };
        let origin = source.origin().ok_or("unbound")?;
        assert_eq!(live_ids(&path, &origin)?, [first]);
        origins.push(toml::from_str::<Origin>(&toml::to_string(&origin)?)?);
    }
    config::update_library(&path, |cfg| {
        for map in [&mut cfg.search_ids, &mut cfg.view_ids] {
            let id = map.remove("A").ok_or(std::io::ErrorKind::NotFound)?;
            map.insert("B".into(), id);
            map.insert("A".into(), crate::ui::papers::new_identity()?);
        }
        cfg.searches.insert("B".into(), "title:Moon".into());
        let mut query = active();
        query.term = "Moon".into();
        let changed = SavedView::capture(&query, &[], &crate::ui::layout::Layout::defaults(&path))
            .map_err(std::io::Error::other)?;
        cfg.views.insert("B".into(), changed);
        Ok(())
    })?;
    for origin in &origins {
        assert_eq!(live_ids(&path, origin)?, [second]);
        assert_eq!(origin.current_name(&config::library(&path)?), Some("B"));
    }
    config::update_library(&path, |cfg| {
        cfg.search_ids
            .insert("B".into(), crate::ui::papers::new_identity()?);
        cfg.view_ids
            .insert("B".into(), crate::ui::papers::new_identity()?);
        Ok(())
    })?;
    for origin in &origins {
        assert_eq!(live_ids(&path, origin), Err("batch-changed"));
    }
    let legacy = Origin::View("A".into());
    assert_eq!(live_ids(&path, &legacy), Err("batch-unbound"));
    let legacy = Origin::Search {
        name: "A".into(),
        filters: match &origins[0] {
            Origin::NamedSearch { filters, .. } => filters.clone(),
            _ => return Err("wrong origin".into()),
        },
    };
    assert!(legacy.valid());
    assert_eq!(live_ids(&path, &legacy), Err("batch-unbound"));
    Ok(())
}

#[test]
fn reattachment_needs_a_current_definition_and_preserves_the_frozen_manuscript() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    let mut before = crate::ui::papers::sample_paper();
    before.origin = Some(Origin::View("Legacy".into()));
    config::update_library(&path, |cfg| {
        cfg.papers.insert("Draft".into(), before.clone());
        cfg.views
            .insert("New".into(), crate::ui::saved_views::test_view());
        Ok(())
    })?;
    let stale = targets(&config::library(&path)?).1.remove(0);
    config::update_library(&path, |cfg| {
        cfg.view_ids
            .insert("New".into(), crate::ui::papers::new_identity()?);
        Ok(())
    })?;
    assert!(rebind(&path, "Draft", &before, &stale).is_err());
    let target = targets(&config::library(&path)?).1.remove(0);
    let after = rebind(&path, "Draft", &before, &target)?;
    assert_ne!(before.origin, after.origin);
    assert!(rebind(&path, "Draft", &before, &target).is_err());
    before.origin = after.origin;
    assert_eq!(config::library(&path)?.papers["Draft"], before);
    Ok(())
}
