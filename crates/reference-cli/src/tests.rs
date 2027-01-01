use super::*;
use reference_application::SearchSort;
use reference_domain::ReferenceId;
use std::fs;
use std::time::Duration;

#[test]
fn reopened_search_checks_membership_even_before_explicit_index_rebuild() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    let tag = seed(&path, 100, Profile::Standard)?;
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
    assert!(run(Some(dir.path()), 100, 1, Profile::Standard).is_err());
    assert_eq!(fs::read(path)?, b"existing");
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn fixture_and_all_measured_operations_are_reproducible() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("new");
    run(Some(&output), 200, 2, Profile::Standard)?;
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
    seed(&path, 100, Profile::Standard)?;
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
    seed(&path, 100, Profile::Standard)?;
    let mut library = Library::new(SqliteStore::open(&path)?);
    let page = library.browse(request(SearchFilter::TitleContains("Study"), 0, 1), None)?;
    let expected: Vec<_> = (1..=50).map(ReferenceId).collect();
    verify(&page, 100, &expected, 1)?;
    Ok(())
}

#[test]
fn rich_option_is_explicit_and_independent_of_keep() -> Result<()> {
    let output = Some(Path::new("new"));
    let parse = |args: &[&str]| -> Result<_> {
        let args: Vec<_> = args.iter().map(std::ffi::OsString::from).collect();
        let (dir, profile) = options(&args)?;
        Ok((dir.map(Path::to_path_buf), profile))
    };
    assert_eq!(parse(&["benchmark"])?, (None, Profile::Standard));
    assert_eq!(parse(&["benchmark", "--rich"])?, (None, Profile::Rich));
    assert_eq!(
        parse(&["benchmark", "--keep", "new"])?,
        (output.map(Path::to_path_buf), Profile::Standard)
    );
    for args in [
        ["benchmark", "--rich", "--keep", "new"],
        ["benchmark", "--keep", "new", "--rich"],
    ] {
        assert_eq!(
            parse(&args)?,
            (output.map(Path::to_path_buf), Profile::Rich)
        );
    }
    assert!(parse(&["benchmark", "--rich", "--rich"]).is_err());
    assert!(parse(&["benchmark", "--rich", "--keep"]).is_err());
    assert!(parse(&["benchmark", "--keep", "--rich"]).is_err());
    assert!(parse(&["benchmark", "--rich", "--typo"]).is_err());
    Ok(())
}

#[test]
fn rich_fixture_keeps_author_links_headings_and_long_abstracts_after_reopen() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("new");
    run(Some(&output), 100, 1, Profile::Rich)?;
    let mut library = Library::new(SqliteStore::open(output.join("library.sqlite3"))?);
    let page = library.search(request(
        SearchFilter::AbstractContains("record 000100"),
        0,
        1,
    ))?;
    assert_eq!(page.total, 1);
    assert_eq!(page.records[0].id, ReferenceId(100));
    let work = &page.records[0].bibliography;
    assert_eq!(work.authors.len(), 10);
    let affiliations = work
        .metadata
        .iter()
        .filter(|f| f.name == "affiliation")
        .map(|f| f.author);
    assert!(affiliations.eq((0..10).map(Some)));
    assert_eq!(
        work.metadata.iter().filter(|f| f.name == "mesh").count(),
        22
    );
    assert_eq!(
        work.metadata.iter().filter(|f| f.name == "keyword").count(),
        5
    );
    assert!(
        work.abstract_text
            .as_ref()
            .is_some_and(|text| text.len() >= 1500)
    );
    Ok(())
}

// Compute expectations for all 100k identities without building an on-disk
// fixture in CI. The real command times exactly these ordered ranges.
#[test]
fn virtual_list_keeps_bounded_prefetch_at_both_ends() {
    assert_eq!(viewport::prefetch(0, 100_000), 0..100);
    assert_eq!(viewport::prefetch(50_013, 100_000), 49_950..50_100);
    assert_eq!(viewport::prefetch(99_999, 100_000), 99_900..100_000);
    assert_eq!(viewport::prefetch(0, 3), 0..3);
}

#[test]
fn projection_rejects_incomplete_detail_and_an_incorrect_combined_match_set() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("grid.sqlite3");
    seed(&path, 200, Profile::Rich)?;
    let mut library = Library::new(SqliteStore::open(path)?);
    viewport::measure(&mut library, 200, 1, true)?;

    // ID 3 matches only the abstract branch of the selective OR.
    let third = library.detail(ReferenceId(3))?.ok_or("missing detail")?;
    let mut changed = third.bibliography.clone();
    changed.abstract_text = Some("Other abstract".into());
    library.edit(&third, &changed)?;
    let err = viewport::measure(&mut library, 200, 1, true)
        .err()
        .ok_or("lost abstract match accepted")?;
    assert_eq!(err.to_string(), "unexpected IDs for advanced_sparse");
    let edited = library.detail(third.id)?.ok_or("missing detail")?;
    library.edit(&edited, &third.bibliography)?;

    // The middle row keeps the same compact fields but loses its metadata.
    let middle = library.detail(ReferenceId(101))?.ok_or("missing detail")?;
    let mut changed = middle.bibliography.clone();
    changed.metadata.clear();
    library.edit(&middle, &changed)?;
    let err = viewport::measure(&mut library, 200, 1, true)
        .err()
        .ok_or("lost detail accepted")?;
    assert_eq!(err.to_string(), "unexpected detail");
    let edited = library.detail(middle.id)?.ok_or("missing detail")?;
    library.edit(&edited, &middle.bibliography)?;

    // ID 144 is outside the first viewport. Its tag is a branch of the OR.
    // Only the combined query should lose an ID.
    let topic = library
        .list_index(
            request(SearchFilter::TitleContains(""), 0, 1),
            reference_application::ListScope::Active(None),
        )?
        .labels
        .into_iter()
        .find(|tag| tag.name == "Topic 1")
        .ok_or("missing topic")?;
    library.set_membership(topic.id, &[ReferenceId(144)], false)?;
    let err = viewport::measure(&mut library, 200, 1, true)
        .err()
        .ok_or("bad query accepted")?;
    assert_eq!(err.to_string(), "unexpected IDs for advanced");
    Ok(())
}

#[test]
fn skew_profile_reopens_a_single_duplicate_group_with_distinct_identifiers() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let output = dir.path().join("new");
    let args = [
        OsString::from("benchmark"),
        OsString::from("--keep"),
        output.clone().into_os_string(),
        OsString::from("--skew"),
    ];
    let (target, profile) = options(&args)?;
    run(target, 100, 2, profile)?;
    assert!(run(target, 100, 1, profile).is_err());
    let library = Library::new(SqliteStore::open(output.join("library.sqlite3"))?);
    let works = library.list()?;
    assert_eq!(works.len(), 100);
    for work in &works {
        let entry = &work.bibliography;
        assert_eq!(entry.title, "Repeated Study");
        assert_eq!(entry.year, Some(2024));
        assert_eq!(entry.pmid, Some(format!("{:08}", work.id.0)));
        assert_eq!(entry.doi, Some(format!("10.1234/example.{}", work.id.0)));
    }
    Ok(())
}

#[test]
fn skew_profile_cannot_be_combined_with_another_profile_or_used_as_a_directory() {
    assert!(options(&["benchmark".into(), "--skew".into()]).is_ok());
    for (a, b) in [
        ("--rich", "--skew"),
        ("--skew", "--rich"),
        ("--skew", "--skew"),
        ("--keep", "--skew"),
    ] {
        assert!(options(&["benchmark".into(), a.into(), b.into()]).is_err());
    }
}

#[test]
fn monitoring_uses_only_reproducible_fixture_sizes() -> Result<()> {
    let parse = |args: &[&str]| -> Result<_> {
        let mut args: Vec<_> = args.iter().map(OsString::from).collect();
        let n = fixture_size(&mut args)?;
        options(&args)?;
        Ok(n)
    };
    assert_eq!(parse(&["benchmark"])?, 100_000);
    assert_eq!(parse(&["benchmark", "--rows", "1000", "--rich"])?, 1_000);
    assert_eq!(parse(&["benchmark", "--rows", "10000"])?, 10_000);
    assert!(parse(&["benchmark", "--rows"]).is_err());
    assert!(parse(&["benchmark", "--rows", "99"]).is_err());
    assert!(parse(&["benchmark", "--rows", "1000", "--rows", "1000"]).is_err());
    assert!(parse(&["benchmark", "--keep", "--rows", "1000", "test"]).is_err());
    Ok(())
}

#[test]
fn monitoring_excludes_exactly_one_cold_sample() {
    let mut samples = vec![
        Duration::from_secs(7),
        Duration::from_millis(2),
        Duration::from_millis(4),
    ];
    assert_eq!(
        metrics::series("query", 5, &mut samples),
        Duration::from_secs(7)
    );
    assert_eq!(
        samples,
        [Duration::from_millis(2), Duration::from_millis(4)]
    );
}
