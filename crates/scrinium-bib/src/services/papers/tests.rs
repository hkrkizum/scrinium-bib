use super::*;
use reference_application::{EditOutcome, ListStore, ReferenceEditor, ReferenceStore, TrashStore};
use reference_domain::{CitationKey, MetadataField, ReferenceKind};
use std::collections::BTreeSet;

type Test = Result<(), Box<dyn std::error::Error>>;

fn bibliographic_data() -> Bibliography {
    Bibliography {
        kind: ReferenceKind::Book,
        title: "Synthetic bibliography".into(),
        authors: vec![Author::Organization("Fictional Archive".into())],
        year: Some(2024),
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: Some("Unpublished abstract".into()),
        metadata: vec![MetadataField {
            name: "research-notes".into(),
            value: "Personal note".into(),
            author: None,
        }],
    }
}

fn capture(works: &[Reference], pages: &[String]) -> Option<Paper> {
    Paper::capture(
        works,
        pages,
        &Sites::new(),
        "style-id",
        &"b".repeat(64),
        "ja-JP",
        None,
    )
}

#[test]
fn review_after_restart_keeps_the_22nd_reference_and_page_even_after_reordering() -> Test {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("book.sqlite3");
    let mut db = SqliteStore::open(&path)?;
    for index in 1..=26 {
        let mut data = bibliographic_data();
        data.title = format!("Study {index}");
        db.insert(
            &CitationKey::new(format!("key{index}")).ok_or("key")?,
            &data,
        )?
        .ok_or("duplicate")?;
    }
    let mut works = db.list()?;
    let new = works.pop().ok_or("new")?;
    let mut pages = vec![String::new(); works.len()];
    pages[21] = "145-148".into();
    works.swap(0, 21);
    pages.swap(0, 21);
    let mut paper = capture(&works, &pages).ok_or("capture")?;
    paper.origin = Some(Origin::View("Current".into()));
    let text = toml::to_string(&paper)?;
    for private in [
        "Study",
        "Fictional",
        "Personal note",
        "Unpublished abstract",
    ] {
        assert!(!text.contains(private));
    }
    let mut updated = works[0].bibliography.clone();
    updated.title = "Updated title".into();
    assert!(matches!(
        db.replace(&works[0], &updated, works[0].citation_key.label())?,
        EditOutcome::Updated
    ));
    drop(db);
    let saved: Paper = toml::from_str(&text)?;
    assert_eq!(paper, saved);
    let live = (2..=26).map(ReferenceId).collect::<Vec<_>>();
    let reviewed = saved.review(&path, Some(&live))?;
    works[0].bibliography = updated;
    assert_eq!(reviewed.works, works);
    assert_eq!(reviewed.pages, pages);
    assert_eq!(reviewed.changed, [works[0].citation_key.publication()]);
    assert_eq!(reviewed.departed, [works[21].citation_key.publication()]);
    assert_eq!(reviewed.added, [new]);
    assert!(reviewed.renamed.is_empty() && reviewed.missing.is_empty());
    assert_eq!(saved.review(&path, Some(&live))?, reviewed);
    assert!(saved.review(&path, None)?.departed.is_empty());
    assert_eq!(saved.review(&path, Some(&[]))?.departed.len(), 25);
    assert!(saved.review(&path, Some(&[ReferenceId(99)])).is_err());
    assert!(saved.review(&path, Some(&[ReferenceId(1); 2])).is_err());
    assert!(saved.review(&path, Some(&[ReferenceId(0)])).is_err());
    Ok(())
}

#[test]
fn merge_and_permanent_deletion_never_reassign_page_locators() -> Test {
    let temp = tempfile::tempdir()?;
    let path = temp.path().join("papers.sqlite3");
    let mut db = SqliteStore::open(&path)?;
    let data = bibliographic_data();
    for key in ["original", "duplicate"] {
        db.insert(&CitationKey::new(key).ok_or("key")?, &data)?
            .ok_or("duplicate key")?;
    }
    let works = db.list()?;
    let paper = capture(&works, &["iii".into(), "206".into()]).ok_or("capture")?;
    let pair = db
        .duplicate_scan()?
        .next_pair(&mut db, &BTreeSet::new())?
        .ok_or("pair")?;
    let undo = db.merge_duplicate(&pair, works[0].id)?;
    let merged = paper.review(&path, None)?;
    assert_eq!(merged.missing, [works[1].citation_key.publication()]);
    assert_eq!(merged.pages, ["iii"]);
    assert_eq!(merged.works.len(), 1);
    assert!(paper.review(&path, Some(&[works[1].id])).is_err());
    db.undo_duplicate_merge(&undo)?;
    assert_eq!(paper.review(&path, None)?.pages, ["iii", "206"]);
    db.move_to_trash(&[works[0].id])?;
    let receipt = db
        .list_rows(&[works[0].id], true)?
        .first()
        .and_then(|row| row.trash)
        .ok_or("receipt")?;
    db.delete_permanently(&[receipt])?;
    let mut renamed = paper;
    renamed.entries[1].key = "old-key".into();
    let review = renamed.review(&path, None)?;
    assert_eq!(review.missing, [works[0].citation_key.publication()]);
    assert_eq!(review.pages, ["206"]);
    assert_eq!(
        review.renamed,
        [("old-key".into(), works[1].citation_key.publication().into())]
    );
    assert!(review.changed.is_empty());
    Ok(())
}

#[test]
fn public_bibliographic_changes_affect_the_fingerprint_but_notes_do_not() {
    let mut data = bibliographic_data();
    let old = fingerprint(&data);
    data.abstract_text = None;
    data.metadata[0].value.clear();
    data.metadata.push(MetadataField {
        name: "url".into(),
        value: "Private profile".into(),
        author: Some(0),
    });
    data.metadata.push(MetadataField {
        name: "unrecognized-import-tag".into(),
        value: "Private source text".into(),
        author: None,
    });
    assert_eq!(old, fingerprint(&data));
    data.metadata.push(MetadataField {
        name: "pages".into(),
        value: "17-20".into(),
        author: None,
    });
    let with_pages = fingerprint(&data);
    assert_ne!(old, with_pages);
    data.authors.push(Author::Person {
        family: "Ab".into(),
        given: "C".into(),
    });
    let author = fingerprint(&data);
    assert_ne!(author, with_pages);
    data.authors[1] = Author::Person {
        family: "A".into(),
        given: "bC".into(),
    };
    assert_ne!(author, fingerprint(&data));
    let before = fingerprint(&data);
    data.metadata.push(MetadataField {
        name: "docket-number".into(),
        value: "A-12".into(),
        author: None,
    });
    assert_ne!(before, fingerprint(&data));
}

#[test]
fn invalid_manuscripts_never_hide_a_truncated_selection() -> Test {
    let mut paper = sample_paper();
    assert!(paper.valid());
    let unknown = format!("extra = 1\n{}", toml::to_string(&paper)?);
    assert!(toml::from_str::<Paper>(&unknown).is_err());
    paper.origin = Some(Origin::View(" ".into()));
    assert!(!paper.valid());
    paper.origin = None;
    let works = (1..=1001)
        .map(|id| {
            Ok(Reference {
                id: ReferenceId(id),
                citation_key: CitationKey::new(format!("study{id}")).ok_or("key")?,
                bibliography: bibliographic_data(),
            })
        })
        .collect::<Result<Vec<_>, &'static str>>()?;
    let pages = vec![String::new(); works.len()];
    assert!(capture(&works[..1000], &pages[..1000]).is_some());
    assert!(capture(&works, &pages).is_none());
    assert!(capture(&works[..1], &pages).is_none());
    assert!(capture(&[], &[]).is_none());
    assert!(capture(&works[..1], &["bad\nlocator".into()]).is_none());
    paper.entries.push(paper.entries[0].clone());
    assert!(!paper.valid());
    paper.entries[0].id = 2;
    assert!(!paper.valid());
    paper.entries[0].key = "other".into();
    assert!(paper.valid());
    paper.entries[0].fingerprint.clear();
    assert!(!paper.valid());
    Ok(())
}

#[test]
fn a_replacement_with_the_same_row_key_and_content_cannot_inherit_a_saved_locator() -> Test {
    let dir = tempfile::tempdir()?;
    let original = dir.path().join("original.sqlite3");
    let replacement = dir.path().join("replacement.sqlite3");
    let key = CitationKey::new("registered").ok_or("key")?;
    let entry = bibliographic_data();
    for file in [&original, &replacement] {
        let mut db = SqliteStore::open(file)?;
        assert_eq!(db.insert(&key, &entry)?, Some(ReferenceId(1)));
    }
    let works = SqliteStore::read_selection(&original, &[ReferenceId(1)])?;
    let token = works[0].citation_key.public_id().ok_or("public id")?;
    let saved = capture(&works, &["37".into()]).ok_or("capture")?;
    assert!(saved.review(&replacement, None).is_err());
    assert_eq!(saved.entries[0].key, token);
    let mut db = SqliteStore::open_existing(&original)?;
    assert!(matches!(
        db.replace(&works[0], &entry, "Updated label")?,
        EditOutcome::Updated
    ));
    let review = saved.review(&original, None)?;
    assert!(review.renamed.is_empty() && review.changed.is_empty());
    assert_eq!(review.pages, ["37"]);

    // Old settings contain the local spelling. A review is read-only.
    let mut legacy = saved;
    legacy.entries[0].key = "registered".into();
    let review = legacy.review(&original, None)?;
    assert_eq!(review.renamed, [("registered".into(), token.into())]);
    assert_eq!(legacy.entries[0].key, "registered");
    assert_eq!(review.pages, ["37"]);
    Ok(())
}
