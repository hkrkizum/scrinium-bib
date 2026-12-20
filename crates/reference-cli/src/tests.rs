use super::*;
use reference_domain::ReferenceId;
use std::fs;

#[test]
fn reopened_search_checks_membership_even_before_explicit_index_rebuild() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    let tag = seed(&path, 100)?;
    let mut library = measure_reopen(&path, 100)?;
    library.set_membership(tag, &[ReferenceId(3)], false)?;
    drop(library);
    assert!(measure_reopen(&path, 100).is_err());
    Ok(())
}

#[test]
fn existing_directory_is_never_used_as_a_benchmark_library() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    fs::write(&path, b"existing")?;
    assert!(run(Some(dir.path()), 100, 1).is_err());
    assert_eq!(fs::read(path)?, b"existing");
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn fixture_and_all_measured_operations_are_reproducible() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("new");
    run(Some(&output), 200, 2)?;
    let mut library = Library::new(SqliteStore::open(output.join("library.sqlite3"))?);
    let all = library.list()?;
    assert_eq!(all.len(), 200);
    for (index, record) in all.iter().enumerate() {
        assert_eq!(record.id, ReferenceId(index as i64 + 1));
        let work = &record.bibliography;
        assert!(!work.title.is_ascii());
        assert!(work.title.contains("Study"));
        assert!(work.year.is_some());
        assert!(!work.authors.is_empty());
        assert!(!work.title.contains("Edited"));
    }
    let page = library.browse(
        SearchRequest {
            filter: SearchFilter::TitleContains("phq-9"),
            sort: SearchSort::Registration,
            offset: 0,
            limit: 50,
            generation: 1,
        },
        None,
    )?;
    assert_eq!(page.page.total, 20);
    assert_eq!(page.page.records[0].id, ReferenceId(3));
    assert_eq!(page.memberships.len(), 40);
    Ok(())
}

#[test]
fn nearest_rank_uses_the_twenty_ninth_sample_of_thirty_for_p95() {
    let mut samples: Vec<_> = (1..=30).rev().map(Duration::from_millis).collect();
    assert_eq!(p95(&mut samples), Duration::from_millis(29));
}

#[test]
fn page_validation_detects_wrong_order_and_duplicate_works() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.sqlite3");
    seed(&path, 100)?;
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut page = library.browse(request(SearchFilter::TitleContains(""), 50, 8), None)?;
    let expected: Vec<_> = (51..=100).map(ReferenceId).collect();
    verify(&page, 100, &expected, 8)?;
    let mut bad_labels = library.browse(request(SearchFilter::TitleContains(""), 50, 8), None)?;
    bad_labels.memberships[1] = bad_labels.memberships[0];
    assert!(verify(&bad_labels, 100, &expected, 8).is_err());
    assert!(verify(&page, 100, &expected, 7).is_err());
    page.page.records.swap(0, 1);
    assert!(verify(&page, 100, &expected, 8).is_err());
    page.page.records[1] = page.page.records[0].clone();
    assert!(verify(&page, 100, &expected, 8).is_err());
    Ok(())
}

#[test]
fn sparse_probe_returns_fifty_out_of_a_hundred_matches() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.sqlite3");
    seed(&path, 100)?;
    let mut library = Library::new(SqliteStore::open(&path)?);
    let page = library.browse(request(SearchFilter::TitleContains("Study"), 0, 1), None)?;
    let expected: Vec<_> = (1..=50).map(ReferenceId).collect();
    verify(&page, 100, &expected, 1)?;
    Ok(())
}
