use super::*;
use crate::ui::{papers::sample_paper, styles::model::samples};

type Test = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_new_name_cannot_overwrite_and_stale_managers_cannot_delete_or_replace() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let before = sample_paper();
    let active = Active {
        name: "Article".into(),
        paper: before.clone(),
    };
    let mut after = before.clone();
    after.entries[0].page = "15".into();
    write(&db, "Article", None, Some(&before))?;
    assert!(active.current(&config::library(&db)?.papers));
    assert!(write(&db, "Article", None, Some(&after)).is_err());
    assert!(write(&db, "Article", Some(&after), None).is_err());
    write(&db, "Article", Some(&before), Some(&after))?;
    assert!(!active.current(&config::library(&db)?.papers));
    assert!(write(&db, "Article", Some(&before), Some(&before)).is_err());
    assert_eq!(config::library(&db)?.papers["Article"], after);
    write(&db, "Article", Some(&after), None)?;
    assert!(!active.current(&config::library(&db)?.papers));
    assert!(config::library(&db)?.papers.is_empty());
    Ok(())
}

#[test]
fn opening_from_the_library_detaches_an_active_paper_but_refreshing_keeps_it() {
    assert!(!Reload::Launch.retains_paper(false, false));
    assert!(Reload::Reconcile.retains_paper(false, false));
    assert!(!Reload::Reconcile.retains_paper(true, false));
    assert!(!Reload::Reconcile.retains_paper(false, true));
}

#[test]
fn changing_to_trash_or_another_library_requires_a_new_preview() {
    let db = Path::new("library.sqlite3");
    assert_eq!(activation_error(db, db, true, false), None);
    assert_eq!(activation_error(db, db, true, true), Some("paper-trash"));
    assert_eq!(activation_error(db, db, false, false), Some("paper-stale"));
    assert_eq!(
        activation_error(db, Path::new("different.sqlite3"), true, false),
        Some("paper-stale")
    );
}

#[test]
fn only_new_candidates_may_open_when_all_saved_records_are_missing() -> Test {
    let mut review = Review {
        missing: vec!["old".into()],
        ..Default::default()
    };
    assert_eq!(empty_notice(&review), Some("paper-no-items"));
    review.added = samples(None)?;
    assert_eq!(empty_notice(&review), Some("paper-only-new"));
    assert!(resolve_members(review.clone(), false).is_none());
    let (added, pages) = resolve_members(review.clone(), true).ok_or("no candidates")?;
    assert_eq!(added, review.added);
    assert_eq!(pages, vec![String::new(); added.len()]);
    review.works = added;
    assert_eq!(empty_notice(&review), None);
    Ok(())
}

#[test]
fn opening_a_paper_never_auto_adds_live_matches_or_assigns_their_pages() -> Test {
    let rows = samples(None)?;
    let first = rows[1].clone();
    let next = rows[0].clone();
    let review = Review {
        works: vec![first.clone()],
        pages: vec!["145".into()],
        sites: Sites::new(),
        missing: vec!["absent".into()],
        changed: vec![],
        renamed: vec![],
        departed: vec![],
        added: vec![next.clone()],
    };
    let fixed = resolve_members(review.clone(), false).ok_or("no fixed selection")?;
    assert_eq!(fixed, (vec![first.clone()], vec!["145".into()]));
    let expanded = resolve_members(review.clone(), true).ok_or("no expanded selection")?;
    assert_eq!(
        expanded,
        (vec![first, next], vec!["145".into(), String::new()])
    );
    let mut excessive = review;
    excessive.added = vec![rows[0].clone(); 1_000];
    assert!(resolve_members(excessive.clone(), true).is_none());
    assert!(resolve_members(excessive, false).is_some());
    Ok(())
}

#[test]
fn a_missing_style_or_an_updated_revision_needs_explicit_review() -> Test {
    let dir = tempfile::tempdir()?;
    let catalog = Catalog::open(dir.path())?;
    let mut paper = sample_paper();
    paper.revision = catalog.resolve(&paper.style)?.revision;
    let fallback = paper.style.clone();
    assert_eq!(availability(&catalog, &paper, &fallback), StyleState::Ready);
    let revision = paper.revision.clone();
    paper.revision = "0".repeat(64);
    let change = availability(&catalog, &paper, &fallback);
    assert_eq!(change, StyleState::Changed(revision.clone()));
    assert_ne!(change, StyleState::Changed("1".repeat(64)));
    paper.style = "urn:unknown:edition".into();
    let missing = availability(&catalog, &paper, &fallback);
    assert_eq!(missing.style_id(&paper), Some(fallback.as_str()));
    assert_eq!(
        missing,
        StyleState::Fallback {
            id: fallback,
            revision
        }
    );
    assert_ne!(
        missing,
        availability(
            &catalog,
            &paper,
            "http://www.zotero.org/styles/nlm-citation-sequence"
        )
    );
    let broken = availability(&catalog, &paper, "urn:unknown:other");
    assert_eq!(broken, StyleState::Unavailable);
    assert_eq!(broken.style_id(&paper), None);
    Ok(())
}

#[test]
fn saved_outputs_reject_a_changed_database_even_if_the_library_selection_is_unchanged() -> Test {
    use reference_application::Library;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let sample = samples(Some(0))?.remove(0);
    let id = library.register("Study", &sample.bibliography)?;
    let records = SqliteStore::read_selection(&db, &[id])?;
    assert!(unchanged(&db, &records));
    let mut altered = records.clone();
    altered[0].bibliography.title = "Changed".into();
    assert!(!unchanged(&db, &altered));
    library.move_to_trash(&[id])?;
    assert!(!unchanged(&db, &records));
    assert!(!unchanged(&db, &[]));
    Ok(())
}

#[test]
fn draft_checks_citation_order_locators_style_and_locale_but_not_metadata() -> Test {
    let mut works = samples(None)?;
    let mut pages = vec![String::new(); works.len()];
    let saved = Checkpoint::new(&works, &pages, &Sites::new(), "style", "en-US");
    let dirty = |works: &[Reference], pages: &[String]| {
        saved.changed(works, pages, &Sites::new(), "style", "en-US")
    };
    assert!(!dirty(&works, &pages));
    works[0].bibliography.title = "Corrected title".into();
    assert!(!dirty(&works, &pages));
    works.swap(0, 1);
    assert!(dirty(&works, &pages));
    works.swap(0, 1);
    pages[0] = "145".into();
    assert!(dirty(&works, &pages));
    pages[0].clear();
    assert!(!dirty(&works, &pages));
    assert!(dirty(&works[1..], &pages[1..]));
    assert!(saved.changed(&works, &pages, &[1].into(), "style", "en-US"));
    assert!(saved.changed(&works, &pages, &Sites::new(), "other", "en-US"));
    assert!(saved.changed(&works, &pages, &Sites::new(), "style", "ja-JP"));
    Ok(())
}

#[test]
fn dirty_manuscript_requires_consent_for_replacement_but_not_a_lossless_refresh() -> Test {
    let works = samples(None)?;
    let mut ids = works.iter().map(|work| work.id).collect::<Vec<_>>();
    assert!(Reload::Launch.replaces(&works, &ids, false));
    ids.reverse();
    assert!(!Reload::Reconcile.replaces(&works, &ids, false));
    assert!(Reload::Reconcile.replaces(&works, &ids[1..], false));
    assert!(Reload::Reconcile.replaces(&works, &[], true));
    Ok(())
}

#[test]
fn accepting_a_different_membership_or_style_is_an_unsaved_change() -> Test {
    let works = samples(None)?;
    let pages = vec![String::new(); works.len()];
    let paper = Paper::capture(
        &works,
        &pages,
        &Sites::new(),
        &sample_paper().style,
        &"1".repeat(64),
        "en-US",
        None,
    )
    .ok_or("invalid manuscript")?;
    let checkpoint = Checkpoint::saved(&paper);
    assert!(!checkpoint.changed(&works, &pages, &Sites::new(), &paper.style, &paper.locale));
    assert!(checkpoint.changed(
        &works[1..],
        &pages[1..],
        &Sites::new(),
        &paper.style,
        &paper.locale
    ));
    assert!(checkpoint.changed(&works, &pages, &Sites::new(), "fallback", &paper.locale));
    Ok(())
}

#[test]
fn identity_tracks_one_manuscript_across_edits_but_not_save_as() -> Test {
    let old = sample_paper();
    let saved = with_identity(old.clone(), Some(&old))?;
    let id = saved.identity.as_ref().ok_or("missing identity")?;
    assert_eq!(id.len(), 32);
    assert!(saved.valid());
    let mut draft = old.clone();
    draft.entries[0].page = "20".into();
    let updated = with_identity(draft, Some(&saved))?;
    assert_eq!(updated.identity, saved.identity);
    let copied = with_identity(saved.clone(), None)?;
    assert_ne!(copied.identity, saved.identity);
    let encoded = toml::to_string(&old)?;
    assert!(!encoded.contains("identity"));
    let legacy: Paper = toml::from_str(&encoded)?;
    assert_eq!(old, legacy);
    let mut bad = saved;
    bad.identity = Some("not an identity".into());
    assert!(!bad.valid());
    Ok(())
}

#[test]
fn every_occurrence_survives_a_round_trip_and_removed_works_never_steal_sites() -> Test {
    use reference_application::Library;
    let temp = tempfile::tempdir()?;
    let db = temp.path().join("sites.sqlite3");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let samples = samples(None)?;
    let ids = ["Alpha", "Beta", "Gamma", "New"]
        .into_iter()
        .zip(samples)
        .map(|(key, record)| library.register(key, &record.bibliography))
        .collect::<Result<Vec<_>, _>>()?;
    let rows = SqliteStore::read_selection(&db, &ids)?;
    let works = [0, 1, 2, 0].map(|i| rows[i].clone());
    let pages = ["14", "16", "21", "35"].map(str::to_owned);
    let sites = [2, 3].into();
    assert!(unchanged(&db, &works));
    let paper = Paper::capture(
        &works,
        &pages,
        &sites,
        &sample_paper().style,
        &"1".repeat(64),
        "en-US",
        None,
    )
    .ok_or("capture repeated work")?;
    let saved: Paper = toml::from_str(&toml::to_string(&paper)?)?;
    let review = saved.review(&db, Some(&ids))?;
    assert_eq!(review.works, works);
    assert_eq!(review.pages, pages);
    assert_eq!(review.sites, sites);
    assert_eq!(review.added, [rows[3].clone()]);
    let mut invalid = saved.clone();
    invalid.entries[3].key = "another".into();
    assert!(!invalid.valid());
    invalid.entries[3] = invalid.entries[0].clone();
    invalid.entries[2].new_site = false;
    assert!(!invalid.valid());
    let mut altered = works.clone();
    altered[3].bibliography.title = "Conflict".into();
    assert!(!unchanged(&db, &altered));
    library.move_to_trash(&[ids[0]])?;
    let review = saved.review(&db, None)?;
    assert_eq!(review.missing, [rows[0].citation_key.publication()]);
    assert_eq!(review.pages, ["16", "21"]);
    assert_eq!(review.sites, [1].into());
    Ok(())
}

#[test]
fn discard_then_apply_selection_reuses_the_saved_order_sites_and_locators() -> Test {
    let rows = samples(None)?;
    let works = [1, 0, 2, 0].map(|i| rows[i].clone());
    let pages = ["7", "145", "27", "167"].map(str::to_owned);
    let saved = Checkpoint::new(&works, &pages, &[2, 3].into(), "old-style", "ja-JP");
    let fresh = [3, 0, 1].map(|i| rows[i].clone()).to_vec();
    let next = saved.reconcile(fresh)?;
    assert_eq!(next.works, [1, 0, 0, 3].map(|i| rows[i].clone()));
    assert_eq!(next.pages, ["7", "145", "167", ""]);
    assert_eq!(next.sites, [2].into());
    assert_eq!(next.removed, [rows[2].citation_key.as_str()]);
    assert_eq!(next.added, [rows[3].citation_key.as_str()]);
    let mut conflicting = rows[..2].to_vec();
    conflicting[0].citation_key = rows[4].citation_key.clone();
    assert!(saved.reconcile(conflicting).is_err());
    assert!(Reload::Reconcile.replaces(&rows[..1], &[rows[0].id, rows[1].id], false));
    Ok(())
}

#[test]
fn deleting_the_active_paper_preserves_the_unsaved_draft_and_detaches_its_name() -> Test {
    let works = samples(Some(0))?;
    let mut paper = sample_paper();
    paper.entries[0].key = works[0].citation_key.publication().into();
    let sites = Sites::new();
    let edited = ["233".into()];
    let original = [paper.entries[0].page.clone()];
    let mut active = Some(Active {
        name: "Article".into(),
        paper: paper.clone(),
    });
    let mut checkpoint = Some(Checkpoint::saved(&paper));
    detach_deleted(&mut active, &mut checkpoint, "Other");
    assert!(active.is_some());
    detach_deleted(&mut active, &mut checkpoint, "Article");
    assert!(active.is_none());
    let saved = checkpoint.ok_or("lost draft comparison")?;
    assert!(saved.changed(&works, &edited, &sites, &paper.style, &paper.locale));
    assert!(!saved.changed(&works, &original, &sites, &paper.style, &paper.locale));
    Ok(())
}

#[test]
fn list_actions_are_named_independently_of_manuscript_files() {
    assert_eq!(
        label("paper-open"),
        "\u{5f15}\u{7528}\u{30ea}\u{30b9}\u{30c8}"
    );
    for key in [
        "paper-manager",
        "paper-duplicate",
        "paper-append",
        "paper-to-project",
    ] {
        assert_ne!(label(key), key);
    }
    for line in include_str!("../view/ja.tsv").lines() {
        if line.starts_with("paper-") || line.starts_with("sync-paper") {
            assert!(!line.contains("\u{539f}\u{7a3f}"));
        }
    }
}

#[test]
fn appending_library_choices_keeps_repeated_sites_and_unsaved_pages() -> Test {
    let rows = samples(None)?;
    let old = [1, 0, 1].map(|i| rows[i].clone());
    let incoming = [0, 3, 2, 3].map(|i| rows[i].id);
    let ids = append_ids(&old, &incoming)?;
    assert_eq!(ids, [1, 0, 3, 2].map(|i| rows[i].id));
    assert!(!Reload::Append.replaces(&old, &ids, false));
    assert!(Reload::Append.replaces(&old, &incoming, false));
    assert!(Reload::Append.retains_paper(false, false));
    let fresh = [1, 0, 3, 2].map(|i| rows[i].clone()).to_vec();
    let pages = ["14", "20", "49"].map(str::to_owned);
    let mut editor =
        super::super::manuscript::reconcile_sites(&old, &pages, &[2].into(), 1, fresh)?;
    editor.separate_additions();
    assert_eq!(editor.works[..old.len()], old);
    assert_eq!(editor.sites, [2, 3].into());
    assert_eq!(editor.pages, ["14", "20", "49", "", ""]);
    assert!(append_ids(&old, &[]).is_err());
    assert!(append_ids(&vec![rows[0].clone(); 1000], &[rows[1].id]).is_err());
    Ok(())
}

#[test]
fn project_transfer_keeps_first_appearance_and_leaves_the_list_bound() -> Test {
    use reference_application::Library;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("list.sqlite3");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let sample = samples(None)?;
    let a = library.register("First", &sample[0].bibliography)?;
    let b = library.register("Second", &sample[1].bibliography)?;
    let rows = SqliteStore::read_selection(&db, &[a, b])?;
    let works = [1, 0, 1].map(|i| rows[i].clone());
    let paper = Paper::capture(
        &works,
        &["12", "15", "28"].map(str::to_owned),
        &[2].into(),
        &sample_paper().style,
        &"1".repeat(64),
        "ja-JP",
        None,
    )
    .ok_or("capture")?;
    let active = Active {
        name: "Study".to_owned(),
        paper: with_identity(paper, None)?,
    };
    write(&db, &active.name, None, Some(&active.paper))?;
    let before = config::library(&db)?.papers;
    let ids = transfer_ids(&db, &works, Some(&active))?;
    assert_eq!(ids, [b, a]);
    assert_eq!(config::library(&db)?.papers, before);
    let mut changed = active.clone();
    changed.paper.entries[0].page = "55".into();
    assert_eq!(
        transfer_ids(&db, &works, Some(&changed)),
        Err("paper-stale")
    );
    library.move_to_trash(&[a])?;
    assert_eq!(transfer_ids(&db, &works, None), Err("paper-stale"));
    Ok(())
}

#[test]
fn discarding_a_draft_never_transfers_a_locator_to_a_different_public_id() -> Test {
    let mut rows = samples(Some(0))?;
    let local = rows[0].citation_key.clone();
    rows[0].citation_key = local.clone().with_token([1; 16]);
    let pages = ["61".to_owned()];
    let sites = Sites::new();
    let checkpoint = Checkpoint::new(&rows, &pages, &sites, "style", "en-US");
    let mut fresh = rows.clone();
    fresh[0].citation_key = fresh[0]
        .citation_key
        .clone()
        .with_label(Some("New spelling".into()));
    assert_eq!(checkpoint.reconcile(fresh.clone())?.pages, pages);
    assert!(!checkpoint.changed(&fresh, &pages, &sites, "style", "en-US"));
    fresh[0].citation_key = local.with_token([2; 16]);
    assert!(checkpoint.reconcile(fresh.clone()).is_err());
    assert!(super::super::manuscript::reconcile(&rows, &pages, 0, fresh.clone()).is_err());
    assert!(checkpoint.changed(&fresh, &pages, &sites, "style", "en-US"));
    Ok(())
}
