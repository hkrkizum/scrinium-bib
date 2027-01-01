use super::*;
use crate::services::{
    papers::{Sites, sample_paper},
    samples::samples,
};
use reference_storage::SqliteStore;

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
fn stale_write_does_not_overwrite_the_reviewed_list_or_its_identity() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    crate::services::research::samples::seed(&db)?;
    let mut works = SqliteStore::read_selection(&db, &[ReferenceId(1)])?;
    let paper = Paper::capture(
        &works,
        &["15".into()],
        &Sites::new(),
        &sample_paper().style,
        &"1".repeat(64),
        "en-US",
        None,
    )
    .ok_or("capture")?;
    let saved =
        persist(&db, "article", None, Some(paper), &works, Save::Explicit)?.ok_or("save")?;
    let mut changed = saved.clone();
    changed.entries[0].page = "87".into();
    works[0].bibliography.title = "New title".to_owned();
    assert_eq!(
        persist(
            &db,
            "article",
            Some(&saved),
            Some(changed),
            &works,
            Save::Explicit
        ),
        Err("paper-stale")
    );
    assert_eq!(config::library(&db)?.papers["article"], saved);
    Ok(())
}

#[test]
fn every_citation_including_repeats_must_match_its_reviewed_record() -> Test {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    crate::services::research::samples::seed(&db)?;
    let mut works = SqliteStore::read_selection(&db, &[ReferenceId(1), ReferenceId(2)])?;
    works.push(works[0].clone());
    let paper = Paper::capture(
        &works,
        &["15".into(), "22".into(), "28".into()],
        &Sites::from([2]),
        &sample_paper().style,
        &"1".repeat(64),
        "en-US",
        None,
    )
    .ok_or("capture")?;
    let save = |replacement, rows: &[reference_domain::Reference]| {
        persist(&db, "test", None, Some(replacement), rows, Save::Explicit)
    };
    assert_eq!(save(paper.clone(), &works[1..]), Err("paper-stale"));
    let mut reversed = works.clone();
    reversed.swap(0, 1);
    assert_eq!(save(paper.clone(), &reversed), Err("paper-stale"));
    let mut stale = paper.clone();
    stale.entries[2].fingerprint = "2".repeat(64);
    assert_eq!(save(stale, &works), Err("paper-stale"));
    let mut wrong = paper.clone();
    wrong.entries[2].key = paper.entries[1].key.clone();
    assert_eq!(save(wrong, &works), Err("paper-stale"));
    assert!(config::library(&db)?.papers.is_empty());
    assert_eq!(
        save(paper.clone(), &works)?.ok_or("missing list")?.entries,
        paper.entries
    );
    Ok(())
}
