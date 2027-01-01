use super::*;
use crate::services::samples::samples;
use reference_application::Library;
use reference_citation::quarto::Format;

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn replacing_the_database_at_the_same_path_never_inherits_export_consent() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let path = dir.path().join("original.json");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let mut b = samples(None)?[0].bibliography.clone();
    let first = library.register("alpha", &b)?;
    drop(library);
    let works = SqliteStore::read_selection(&db, &[first])?;
    let export = quarto::prepare(&works)?;
    export.save(&path)?;
    let set = Registry::at(dir.path(), &db)?;
    let link = set.track(&path, Source::Fixed(vec![first.0]), &works, &export)?;
    assert_eq!(SqliteStore::enable_tracked_exports(&db)?, link.instance);
    let backup = dir.path().join("backup");
    SqliteStore::open_existing(&db)?.backup_to(&backup)?;
    assert_eq!(SqliteStore::export_identity(&db)?, link.instance);
    fs::rename(&db, dir.path().join("old.sqlite3"))?;
    let mut other = Library::new(SqliteStore::open(&db)?);
    b.title = "Other library with the same key".into();
    assert_eq!(other.register("alpha", &b)?, first);
    drop(other);
    let reopened = Registry::at(dir.path(), &db)?;
    assert_eq!(reopened.run(&link, None), Err(LIBRARY));
    assert_ne!(SqliteStore::enable_tracked_exports(&db)?, link.instance);
    assert_eq!(reopened.run(&link, None), Err(LIBRARY));
    assert_eq!(fs::read_to_string(&path)?, export.content());

    let restored = SqliteStore::restore_from(&backup, dir.path().join("recovered"))?;
    fs::copy(restored.database, &db)?;
    Library::new(SqliteStore::open_existing(&db)?).edit(&works[0], &b)?;
    assert_eq!(reopened.run(&link, None), Err(LIBRARY));
    assert_eq!(fs::read_to_string(&path)?, export.content());
    reopened.stop(&link)?;
    Ok(())
}

#[test]
fn updates_require_registration_and_never_resume_after_stop() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let path = dir.path().join("paper.bib");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let set = Registry::at(dir.path(), &db)?;
    let first = library.register("alpha", &samples(None)?[0].bibliography)?;
    let works = SqliteStore::read_selection(&db, &[first])?;
    let export = quarto::prepare_as(&works, Format::BibLaTex)?;
    export.save(&path)?;
    assert!(set.list()?.is_empty());
    let link = set.track(&path, Source::Fixed(vec![first.0]), &works, &export)?;
    assert_eq!(set.list()?.as_slice(), std::slice::from_ref(&link));
    assert!(
        set.track(&path, Source::Fixed(vec![first.0]), &works, &export)
            .is_err()
    );
    let mut b = works[0].bibliography.clone();
    b.title = "Important correction".into();
    library.edit(&works[0], &b)?;
    assert_eq!(set.run(&link, None)?, Status::Updated);
    assert!(fs::read_to_string(&path)?.contains("Important correction"));
    let current = set.list()?.remove(0);
    assert_eq!(set.run(&current, None)?, Status::Same);
    assert!(set.stop(&link).is_err());
    set.stop(&current)?;
    assert!(set.list()?.is_empty());
    assert!(set.run(&current, None).is_err());
    assert!(path.is_file());
    Ok(())
}

#[test]
fn registry_rename_failure_after_replacement_recovers_without_rewriting() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let path = dir.path().join("paper.json");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let id = library.register("alpha", &samples(None)?[0].bibliography)?;
    let works = SqliteStore::read_selection(&db, &[id])?;
    let export = quarto::prepare(&works)?;
    export.save(&path)?;
    let registry = Registry::at(dir.path(), &db)?;
    let link = registry.track(&path, Source::Fixed(vec![id.0]), &works, &export)?;
    let mut changed = works[0].bibliography.clone();
    changed.title = "Corrected title".into();
    library.edit(&works[0], &changed)?;

    // Block only the final registry rename, after the actual replacement.
    let previous = dir.path().join("previous");
    let result = registry.run_with(&link, None, |data| {
        replace(&link.path, &link.digest, |file| file.write_all(data))?;
        fs::rename(&registry.file, &previous).map_err(|_| LOCAL)?;
        fs::create_dir(&registry.file).map_err(|_| LOCAL)?;
        Ok(())
    });
    assert_eq!(result, Ok(Status::TrackingPending));
    let pending = registry.file.with_extension("pending");
    assert!(pending.is_file());
    let output = fs::read_to_string(&path)?;
    assert!(output.contains("Corrected title"));
    fs::remove_dir(&registry.file)?;
    fs::rename(previous, &registry.file)?;
    fs::File::options()
        .write(true)
        .open(&path)?
        .set_modified(std::time::UNIX_EPOCH)?;
    let modified = path.metadata()?.modified()?;

    let reopened = Registry::at(dir.path(), &db)?;
    let current = reopened.list()?.remove(0);
    assert!(!pending.exists());
    assert_eq!(current.digest, digest(output.as_bytes()));
    assert_eq!(reopened.run(&current, None)?, Status::Same);
    assert_eq!(fs::read_to_string(&path)?, output);
    assert_eq!(path.metadata()?.modified()?, modified);
    Ok(())
}

#[test]
fn deletion_needs_confirmation_for_the_exact_reviewed_snapshot() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let path = dir.path().join("paper.json");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let set = Registry::at(dir.path(), &db)?;
    let b = samples(None)?[0].bibliography.clone();
    let a = library.register("alpha", &b)?;
    let z = library.register("beta", &b)?;
    let rows = SqliteStore::read_selection(&db, &[a, z])?;
    let export = quarto::prepare(&rows)?;
    export.save(&path)?;
    let mut paper = crate::services::papers::sample_paper();
    let id = crate::services::papers::new_identity()?;
    paper.identity = Some(id.clone());
    paper.entries[0].id = a.0;
    paper.entries[0].key = rows[0].citation_key.publication().into();
    let mut more = paper.entries[0].clone();
    more.id = z.0;
    more.key = rows[1].citation_key.publication().into();
    paper.entries.push(more);
    config::update_library(&db, |s| {
        s.papers.insert("A".into(), paper.clone());
        Ok(())
    })?;
    let link = set.track(&path, Source::Paper(id), &rows, &export)?;
    paper.entries.pop();
    config::update_library(&db, |s| {
        s.papers.insert("A".into(), paper.clone());
        Ok(())
    })?;
    let Status::Review {
        digest, removed, ..
    } = set.run(&link, None)?
    else {
        return Err("no review".into());
    };
    assert_eq!(removed, [rows[1].citation_key.publication()]);
    assert_eq!(fs::read_to_string(&path)?, export.content());
    let mut changed = b;
    changed.title = "New revision".into();
    library.edit(&rows[0], &changed)?;
    let Status::Review { digest, .. } = set.run(&link, Some(&digest))? else {
        return Err("stale review accepted".into());
    };
    assert_eq!(set.run(&link, Some(&digest))?, Status::Updated);
    let latest = set.list()?.remove(0);
    paper.identity = Some(crate::services::papers::new_identity()?);
    config::update_library(&db, |s| {
        s.papers.insert("A".into(), paper);
        Ok(())
    })?;
    assert!(set.run(&latest, None).is_err());
    assert!(!fs::read_to_string(&path)?.contains(rows[1].citation_key.publication()));
    Ok(())
}

#[test]
fn modified_missing_or_failed_destinations_preserve_the_previous_file() -> Test {
    let dir = tempfile::tempdir()?;
    let dest = dir.path().join("refs.json");
    let expected = digest(b"before");
    fs::write(&dest, "before")?;
    let failed = replace(&dest, &expected, |temp| {
        temp.write_all(b"partial")?;
        Err(io::ErrorKind::StorageFull.into())
    });
    assert!(failed.is_err());
    assert_eq!(fs::read(&dest)?, b"before");
    assert_eq!(
        replace(&dest, &expected, |temp| {
            temp.write_all(b"next")?;
            fs::write(&dest, "concurrent editor")
        }),
        Err("sync-external")
    );
    assert_eq!(fs::read(&dest)?, b"concurrent editor");
    fs::remove_file(&dest)?;
    assert_eq!(replace(&dest, &expected, |_| Ok(())), Err("sync-external"));
    assert!(!dest.exists());
    Ok(())
}

#[test]
fn tracked_search_follows_rename_and_additions_but_refuses_a_recreated_name() -> Test {
    use crate::{
        contracts::{Query, Scope, SearchField},
        policy::Filters,
    };
    use reference_application::{PdfFilter, SearchSort};

    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let dest = tmp.path().join("sources.json");
    let mut app = Library::new(SqliteStore::open(&db)?);
    let registry = Registry::at(tmp.path(), &db)?;
    let mut b = samples(None)?[0].bibliography.clone();
    b.title = "Review one".into();
    let first = app.register("alpha", &b)?;
    let rows = SqliteStore::read_selection(&db, &[first])?;
    let export = quarto::prepare(&rows)?;
    let id = crate::services::papers::new_identity()?;
    config::update_library(&db, |cfg| {
        cfg.searches.insert("A".into(), "title:review".into());
        cfg.search_ids.insert("A".into(), id.clone());
        Ok(())
    })?;
    let query = Query {
        field: SearchField::Advanced,
        term: String::new(),
        scope: Scope::All,
        sort: SearchSort::Registration,
        pdf: PdfFilter::All,
        limit: 50,
        offset: 0,
        generation: 0,
    };
    let origin = Origin::NamedSearch {
        id: id.clone(),
        name: "A".into(),
        filters: Filters::capture(&query, None)?,
    };
    export.save(&dest)?;
    let link = registry.track(&dest, Source::Live(origin), &rows, &export)?;
    config::update_library(&db, |cfg| {
        cfg.searches.insert("B".into(), "title:review".into());
        cfg.search_ids.remove("A");
        cfg.search_ids.insert("B".into(), id);
        cfg.search_ids
            .insert("A".into(), crate::services::papers::new_identity()?);
        cfg.searches.insert("A".into(), "title:other".into());
        Ok(())
    })?;
    b.title = "Review two".into();
    let second = app.register("beta", &b)?;
    assert_eq!(registry.run(&link, None)?, Status::Updated);
    let rows = SqliteStore::read_selection(&db, &[first, second])?;
    assert_eq!(
        registry.list()?[0].keys,
        [
            rows[0].citation_key.publication(),
            rows[1].citation_key.publication()
        ]
    );
    config::update_library(&db, |cfg| {
        cfg.search_ids
            .insert("B".into(), crate::services::papers::new_identity()?);
        Ok(())
    })?;
    assert_eq!(registry.run(&registry.list()?[0], None), Err(SOURCE));
    Ok(())
}

#[test]
fn an_existing_unicode_export_needs_approval_before_switching_to_a_public_id() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let path = dir.path().join("legacy.json");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let old = "\u{5c71}\u{7530}2024";
    let first = library.register(old, &samples(None)?[0].bibliography)?;
    let set = Registry::at(dir.path(), &db)?;
    let original = format!(r#"[{{"id":"{old}"}}]"#);
    fs::write(&path, &original)?;
    let link = Link {
        instance: SqliteStore::enable_tracked_exports(&db)?,
        path: path.canonicalize()?,
        source: Source::Fixed(vec![first.0]),
        format: Format::CslJson,
        digest: digest(original.as_bytes()),
        keys: vec![old.into()],
        owners: Owners::default(),
        waiting: None,
    };
    set.edit(|links| {
        links.push(link.clone());
        Ok(())
    })?;
    let Status::Review {
        digest, removed, ..
    } = set.run(&link, None)?
    else {
        return Err("replacing a published key requires confirmation".into());
    };
    assert_eq!(removed, [old]);
    assert_eq!(fs::read_to_string(&path)?, original);
    assert_eq!(set.run(&link, Some(&digest))?, Status::Updated);
    let rows = SqliteStore::read_selection(&db, &[first])?;
    let public = rows[0].citation_key.publication();
    assert_ne!(public, old);
    assert_eq!(set.list()?[0].keys, [public]);
    assert!(fs::read_to_string(&path)?.contains(public));
    Ok(())
}

#[test]
fn interrupted_tracking_recovers_only_the_exact_new_bibliography() -> Test {
    for version in ["old", "new", "external", "other-link", "offline"] {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let path = dir.path().join("tracked.json");
        let mut library = Library::new(SqliteStore::open(&db)?);
        let first = library.register("alpha", &samples(None)?[0].bibliography)?;
        let works = SqliteStore::read_selection(&db, &[first])?;
        let export = quarto::prepare(&works)?;
        export.save(&path)?;
        let registry = Registry::at(dir.path(), &db)?;
        let old = registry.track(&path, Source::Fixed(vec![first.0]), &works, &export)?;
        let mut next = old.clone();
        next.digest = digest(b"new output");
        next.keys = vec!["revised".into()];
        next.owners
            .insert("revised".into(), Some(Owner::from_work(&works[0])));
        if version == "other-link" {
            next.source = Source::Fixed(vec![first.0 + 1]);
        }
        // Crash after staging the new tracking file, on either side of persist.
        let pending = registry.file.with_extension("pending");
        fs::write(&pending, serde_json::to_vec(&[&next])?)?;
        match version {
            "old" => {}
            "external" => fs::write(&path, b"author edits")?,
            _ => fs::write(&path, b"new output")?,
        }
        let content = fs::read(&path)?;
        let restarted = Registry::at(dir.path(), &db)?;
        if version == "offline" {
            fs::remove_file(&path)?;
            let suspended = restarted.list()?;
            assert!(suspended[0].waiting.is_some());
            assert_eq!(restarted.run(&suspended[0], None), Err("repair36-waiting"));
            assert!(!pending.exists());
            fs::write(&path, &content)?;
        }
        if version == "other-link" {
            assert_eq!(restarted.list(), Err(LOCAL));
        } else {
            let expected = if matches!(version, "new" | "offline") {
                next
            } else {
                old
            };
            assert_eq!(restarted.list()?, std::slice::from_ref(&expected));
            assert!(!pending.exists());
            assert_eq!(restarted.list()?, std::slice::from_ref(&expected));
            if version == "external" {
                assert_eq!(restarted.run(&expected, None), Err(EXTERNAL));
            }
        }
        assert_eq!(fs::read(&path)?, content);
    }
    Ok(())
}

#[test]
fn offline_pending_export_does_not_block_another_update_or_stop() -> Test {
    for version in ["old", "new", "external"] {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join("library.sqlite3");
        let mut library = Library::new(SqliteStore::open(&db)?);
        let first = library.register("alpha", &samples(None)?[0].bibliography)?;
        let works = SqliteStore::read_selection(&db, &[first])?;
        let export = quarto::prepare(&works)?;
        let set = Registry::at(dir.path(), &db)?;
        let register = |name: &str| -> Result<Link, Box<dyn std::error::Error>> {
            let path = dir.path().join(name);
            export.save(&path)?;
            Ok(set.track(&path, Source::Fixed(vec![first.0]), &works, &export)?)
        };
        let a = register("a.json")?;
        let b = register("b.json")?;
        let mut next = a.clone();
        next.digest = digest(b"new");
        fs::write(
            set.file.with_extension("pending"),
            serde_json::to_vec(&[&next, &b])?,
        )?;
        fs::remove_file(&a.path)?;
        let mut changed = works[0].bibliography.clone();
        changed.title = "New title".into();
        library.edit(&works[0], &changed)?;
        assert_eq!(set.list()?.len(), 2);
        assert_eq!(set.run(&b, None)?, Status::Updated);
        set.stop(&set.list()?[1])?;
        assert!(!a.path.exists());
        let text = if version == "old" {
            export.content()
        } else {
            version
        };
        fs::write(&a.path, text)?;
        let reopened = Registry::at(dir.path(), &db)?;
        assert_eq!(
            reopened.list()?,
            vec![if version == "new" { next } else { a.clone() }]
        );
        if version == "external" {
            assert_eq!(reopened.run(&a, None), Err(EXTERNAL));
        }
        assert_eq!(fs::read_to_string(&a.path)?, text);
    }
    Ok(())
}

#[test]
fn collection_swaps_require_approval_even_when_the_export_is_byte_identical() -> Test {
    use crate::contracts::{Query, Scope, SearchField};
    use reference_application::{PdfFilter, SearchSort};
    use reference_domain::LabelKind;

    for identical in [false, true] {
        let tmp = tempfile::tempdir()?;
        let db = tmp.path().join("library.sqlite3");
        let path = tmp.path().join("tracked.json");
        let mut library = Library::new(SqliteStore::open(&db)?);
        let mut article = samples(None)?[0].bibliography.clone();
        article.title = "Original".into();
        let native = "\u{5c71}\u{7530}2024";
        let first = library.register(native, &article)?;
        let label = library.create_label(LabelKind::Collection, "Reading")?;
        library.set_membership(label.id, &[first], true)?;
        let source = batch::Source {
            target: batch::Target::Collection(label.clone()),
            query: Query {
                field: SearchField::Title,
                term: String::new(),
                scope: Scope::All,
                sort: SearchSort::Registration,
                pdf: PdfFilter::All,
                limit: 50,
                offset: 0,
                generation: 0,
            },
            scope: None,
        };
        let rows = SqliteStore::read_selection(&db, &[first])?;
        if !identical {
            article.title = "Replacement".into();
        }
        let second = library.register("second", &article)?;
        let replacement = SqliteStore::read_selection(&db, &[second])?;
        let alias = replacement[0].citation_key.publication().to_owned();
        // Simulate a pre-upgrade, user-chosen spelling that happens to be
        // the public ID of another record. The legacy owner must survive.
        let mut legacy = rows.clone();
        legacy[0].citation_key = reference_domain::CitationKey::new(&alias).ok_or(SOURCE)?;
        let export = quarto::prepare(&legacy)?;
        assert_eq!(
            export.content() == quarto::prepare(&replacement)?.content(),
            identical
        );
        export.save(&path)?;
        let registry = Registry::at(tmp.path(), &db)?;
        let link = Link {
            instance: SqliteStore::enable_tracked_exports(&db)?,
            path: path.canonicalize()?,
            source: Source::Live(source.origin().ok_or(SOURCE)?),
            format: Format::CslJson,
            digest: digest(export.content().as_bytes()),
            keys: vec![alias.clone()],
            owners: Owners::from([(alias.clone(), Some(Owner::from_work(&rows[0])))]),
            waiting: None,
        };
        registry.edit(|links| {
            links.push(link.clone());
            Ok(())
        })?;
        library.set_membership(label.id, &[first], false)?;
        library.set_membership(label.id, &[second], true)?;
        let Status::Review {
            digest, changed, ..
        } = registry.run(&link, None)?
        else {
            return Err("reassigned citation silently accepted".into());
        };
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].key, alias);
        assert_eq!(changed[0].previous.as_ref().ok_or(SOURCE)?.id, first.0);
        assert_eq!(changed[0].next.id, second.0);
        assert_eq!(changed[0].next.title, article.title);
        assert_eq!(fs::read_to_string(&path)?, export.content());
        if identical {
            assert_eq!(registry.run(&link, Some(&digest))?, Status::Updated);
            let reopened = Registry::at(tmp.path(), &db)?;
            let current = reopened.list()?.remove(0);
            assert_eq!(reopened.run(&current, None)?, Status::Same);
            continue;
        }
        // Removing a legacy key does not make its previous owner safe to forget.
        library.set_membership(label.id, &[second], false)?;
        let keeper = library.register("keeper", &samples(None)?[1].bibliography)?;
        library.set_membership(label.id, &[keeper], true)?;
        let Status::Review {
            digest: removal, ..
        } = registry.run(&link, Some(&digest))?
        else {
            return Err("removal accepted with a stale approval".into());
        };
        assert_eq!(registry.run(&link, Some(&removal))?, Status::Updated);
        let reopened = Registry::at(tmp.path(), &db)?;
        let current = reopened.list()?.remove(0);
        library.set_membership(label.id, &[second], true)?;
        let Status::Review {
            digest: reintroduced,
            changed,
            ..
        } = reopened.run(&current, Some(&digest))?
        else {
            return Err("reintroduced key silently accepted".into());
        };
        assert_eq!(changed[0].previous.as_ref().ok_or(SOURCE)?.id, first.0);
        assert_eq!(
            reopened.run(&current, Some(&reintroduced))?,
            Status::Updated
        );
        assert_eq!(
            reopened.run(&reopened.list()?.remove(0), None)?,
            Status::Same
        );
    }
    Ok(())
}

#[test]
fn key_only_registry_needs_one_review_and_does_not_rewrite_unchanged_output() -> Test {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite3");
    let path = tmp.path().join("tracked.json");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let registry = Registry::at(tmp.path(), &db)?;
    let id = library.register("old", &samples(None)?[0].bibliography)?;
    let rows = SqliteStore::read_selection(&db, &[id])?;
    let export = quarto::prepare(&rows)?;
    export.save(&path)?;
    let link = registry.track(&path, Source::Fixed(vec![id.0]), &rows, &export)?;
    assert_eq!(link.keys, [rows[0].citation_key.publication()]);
    let legacy = serde_json::json!([{
        "instance": link.instance,
        "path": link.path,
        "source": link.source,
        "format": link.format,
        "digest": link.digest,
        "keys": link.keys
    }]);
    fs::write(&registry.file, serde_json::to_vec(&legacy)?)?;
    let legacy = registry.list()?.remove(0);
    let before = path.metadata()?.modified()?;
    let Status::Review { digest, .. } = registry.run(&legacy, None)? else {
        return Err("missing ownership silently trusted".into());
    };
    assert_eq!(registry.run(&legacy, Some(&digest))?, Status::Updated);
    assert_eq!(registry.run(&registry.list()?[0], None)?, Status::Same);
    assert_eq!(path.metadata()?.modified()?, before);
    Ok(())
}

#[test]
fn a_paper_pointing_to_another_public_id_cannot_refresh_a_tracked_bibliography() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let path = dir.path().join("paper.json");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let b = samples(None)?[0].bibliography.clone();
    let id = library.register("article", &b)?;
    let rows = SqliteStore::read_selection(&db, &[id])?;
    let export = quarto::prepare(&rows)?;
    export.save(&path)?;
    let mut paper = crate::services::papers::sample_paper();
    let identity = crate::services::papers::new_identity()?;
    paper.identity = Some(identity.clone());
    paper.entries[0].id = id.0;
    paper.entries[0].key = rows[0].citation_key.publication().into();
    config::update_library(&db, |cfg| {
        cfg.papers.insert("A".into(), paper.clone());
        Ok(())
    })?;
    let registry = Registry::at(dir.path(), &db)?;
    let link = registry.track(&path, Source::Paper(identity), &rows, &export)?;
    let mut edited = b;
    edited.title = "Updated title".into();
    library.edit(&rows[0], &edited)?;
    paper.entries[0].key = reference_domain::citation_id([7; 16]);
    config::update_library(&db, |cfg| {
        cfg.papers.insert("A".into(), paper);
        Ok(())
    })?;
    assert_eq!(registry.run(&link, None), Err(SOURCE));
    assert_eq!(fs::read_to_string(&path)?, export.content());
    Ok(())
}

#[test]
fn scoped_refresh_does_not_touch_unrelated_fixed_outputs_and_keeps_legacy_sources_conservative()
-> Test {
    use crate::config::changes;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let output = dir.path().join("paper.json");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let id = library.register("alpha", &samples(None)?[0].bibliography)?;
    let works = SqliteStore::read_selection(&db, &[id])?;
    let export = quarto::prepare(&works)?;
    export.save(&output)?;
    let mut link = Registry::at(dir.path(), &db)?.track(
        &output,
        Source::Fixed(vec![id.0]),
        &works,
        &export,
    )?;
    let inbox = changes::subscribe(&db);
    changes::attachment_changed(&db, id);
    assert!(!link.affected(&inbox.take()));
    changes::paper_changed(&db, ReferenceId(id.0 + 1));
    let unrelated = inbox.take();
    assert!(!link.affected(&unrelated));
    changes::paper_changed(&db, id);
    let matching = inbox.take();
    assert!(link.affected(&matching));
    link.source = Source::Paper("test".into());
    assert!(!link.affected(&unrelated));
    assert!(link.affected(&matching));
    link.owners.clear();
    assert!(link.affected(&unrelated));
    link.source = Source::Live(Origin::View("saved".into()));
    assert!(link.affected(&unrelated));
    changes::changed(&db);
    assert!(link.affected(&inbox.take()));
    Ok(())
}

#[test]
fn tracking_rejects_mixed_exports_and_mislabeled_files_without_poisoning_the_registry() -> Test {
    let root = tempfile::tempdir()?;
    let db = root.path().join("library");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let data = samples(None)?;
    let a = library.register("alpha", &data[0].bibliography)?;
    let b = library.register("beta", &data[1].bibliography)?;
    let first = SqliteStore::read_selection(&db, &[a])?;
    let other = SqliteStore::read_selection(&db, &[b])?;
    let export = quarto::prepare(&first)?;
    let path = root.path().join("original.json");
    export.save(&path)?;
    let registry = Registry::at(root.path(), &db)?;
    assert!(
        registry
            .track(&path, Source::Fixed(vec![b.0]), &other, &export)
            .is_err()
    );
    assert!(registry.list()?.is_empty());
    assert_eq!(fs::read_to_string(&path)?, export.content());
    let pair = SqliteStore::read_selection(&db, &[a, b])?;
    let ordered = quarto::prepare(&pair)?;
    let pair_path = root.path().join("ordered.json");
    ordered.save(&pair_path)?;
    assert!(
        registry
            .track(&pair_path, Source::Fixed(vec![b.0, a.0]), &pair, &ordered)
            .is_err()
    );
    assert!(registry.list()?.is_empty());
    let link = registry.track(&path, Source::Fixed(vec![a.0]), &first, &export)?;
    let invalid = root.path().join("wrong.bib");
    fs::copy(&path, &invalid)?;
    assert!(
        registry
            .track(&invalid, Source::Fixed(vec![a.0]), &first, &export)
            .is_err()
    );
    assert_eq!(registry.list()?, [link]);
    Ok(())
}
