mod support;

use std::path::Path;

use reference_application::{Library, SearchFilter, SearchPage, SearchRequest, SearchSort};
use reference_domain::{Author, LabelKind};
use reference_storage::SqliteStore;
use support::{TestResult, fixtures};

fn seeded(path: &Path) -> TestResult<Library<SqliteStore>> {
    let mut library = Library::new(SqliteStore::open(path)?);
    for source in fixtures()? {
        library.register(&source.id, &source.bibliography())?;
    }
    Ok(library)
}

fn request(filter: SearchFilter<'_>) -> SearchRequest<'_> {
    SearchRequest {
        filter,
        sort: SearchSort::Registration,
        offset: 0,
        limit: 50,
        generation: 7,
    }
}

fn keys(page: &SearchPage) -> Vec<&str> {
    page.records
        .iter()
        .map(|r| r.citation_key.as_str())
        .collect()
}

#[test]
fn identifiers_do_not_match_longer_identifiers_sharing_a_prefix() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    // Only two records have an exact identifier.
    rusqlite::Connection::open(&path)?.execute_batch(
        "WITH RECURSIVE seq(n) AS (
            SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 2049
         )
         INSERT INTO works (citation_key, kind, title, year, doi)
         SELECT 'k' || n, 'report', 'Study', n,
             CASE WHEN n IN (1, 2049) THEN '10.1234/shared' ELSE '10.1234/shared-part' END
         FROM seq",
    )?;
    let query = SearchRequest {
        sort: SearchSort::YearDescending,
        ..request(SearchFilter::Doi("DOI:10.1234/SHARED"))
    };
    assert_eq!(keys(&library.search(query)?), ["k2049", "k1"]);
    let mut partial = library.search(request(SearchFilter::CitationKey("k2")))?;
    let before = partial.records.remove(0);
    let mut changed = before.bibliography.clone();
    changed.doi = Some("10.1234/other".into());
    library.edit(&before, &changed)?;
    assert_eq!(keys(&library.search(query)?), ["k2049", "k1"]);
    let page = library.search(SearchRequest {
        offset: 1,
        limit: 1,
        ..query
    })?;
    assert_eq!(page.total, 2);
    assert_eq!(keys(&page), ["k1"]);
    Ok(())
}

#[test]
fn the_bounded_phrase_probe_does_not_truncate_dense_queries() -> TestResult {
    use reference_application::{ListScope, PdfFilter};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    rusqlite::Connection::open(&path)?.execute_batch(
        "WITH RECURSIVE seq(n) AS (
            SELECT 1 UNION ALL SELECT n + 1 FROM seq WHERE n < 2050
         )
         INSERT INTO works(citation_key,kind,title,year)
         SELECT 'k' || n,'report',
           CASE WHEN n<=2048 THEN 'Unique group common'
                WHEN n=2049 THEN 'Group common' ELSE 'Common' END,n FROM seq",
    )?;
    for (term, total) in [("unique", 2048), ("group", 2049), ("common", 2050)] {
        let query = SearchRequest {
            sort: SearchSort::YearDescending,
            offset: 1,
            limit: 2,
            ..request(SearchFilter::TitleContains(term))
        };
        let page = library.search(query)?;
        assert_eq!(page.total, total);
        assert_eq!(
            keys(&page),
            [format!("k{}", total - 1), format!("k{}", total - 2)]
        );
        let ids = library.list_index(query, ListScope::Active(None))?.ids;
        assert_eq!(ids.len() as u64, total);
        assert!(ids.iter().map(|id| id.0).eq((1..=total as i64).rev()));
        assert!(SqliteStore::read_batch_index(&path, query, None, PdfFilter::All)?.is_none());
        let query = SearchRequest {
            sort: SearchSort::Registration,
            limit: total as u32,
            ..query
        };
        let ids = library.list_index(query, ListScope::Active(None))?.ids;
        assert!(ids.iter().map(|id| id.0).eq(1..=total as i64));
        let batch = SqliteStore::read_batch_index(&path, query, None, PdfFilter::All)?;
        assert_eq!(batch.map(|index| index.ids), Some(ids));
    }
    Ok(())
}

#[test]
fn dense_matches_keep_the_same_scope_counts_and_order_at_page_boundaries() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = Library::new(SqliteStore::open(dir.path().join("library.sqlite"))?);
    let mut work = fixtures()?[0].bibliography();
    work.authors.push(Author::Organization("Second".into()));
    let tag = library.create_label(LabelKind::Tag, "subset")?;
    let mut ids = Vec::new();
    for number in 0..110 {
        work.title = if number % 11 == 0 { "Other" } else { "Abc" }.into();
        let id = library.register(&format!("key{number}"), &work)?;
        if number % 11 != 0 && number % 3 != 0 {
            ids.push(id);
        }
    }
    library.set_membership(tag.id, &ids, true)?;
    let removed = ids.remove(17);
    library.move_to_trash(&[removed])?;
    for term in ["a", "abc"] {
        let query = request(SearchFilter::TitleContains(term));
        for (offset, limit) in [(0, 50), (50, 50), (100, 50), (1, 0), (0, u32::MAX)] {
            let result = library.browse(
                SearchRequest {
                    offset,
                    limit,
                    ..query
                },
                Some(tag.id),
            )?;
            let expected = ids
                .iter()
                .copied()
                .skip(offset as usize)
                .take(limit as usize);
            assert_eq!(result.page.total, ids.len() as u64);
            assert_eq!(result.page.generation, query.generation);
            assert_eq!(result.memberships.len(), result.page.records.len());
            assert!(result.page.records.iter().map(|w| w.id).eq(expected));
            assert!(
                result
                    .page
                    .records
                    .iter()
                    .all(|w| w.bibliography.authors.len() == 2)
            );
        }
        let trash = library.browse_trash(query)?;
        assert_eq!(trash.page.total, 1);
        assert_eq!(trash.page.records[0].id, removed);
    }
    Ok(())
}

#[test]
fn search_distinguishes_people_organizations_publications_and_years() -> TestResult {
    use SearchFilter::*;
    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let mut work = fixtures()?[0].bibliography();
    work.year = None;
    work.container_title = Some("Journal of \u{ff21}BC-7".into());
    work.authors = vec![
        Author::Person {
            family: "Smith".into(),
            given: "FRAN".into(),
        },
        Author::Organization("SMITH group".into()),
    ];
    library.register("same", &work)?;
    for (filter, expected) in [
        (
            AuthorContains("\u{5c71}\u{7530}"),
            vec!["study2024a", "study2024b"],
        ),
        (
            AuthorContains("\u{7814}\u{7a76}\u{73ed}"),
            vec!["group2025"],
        ),
        (AuthorContains("smith fran"), vec!["same"]),
        (AuthorContains("smith"), vec!["same"]),
        (AuthorContains("fran smith"), vec![]),
        (ContainerContains("abC-7"), vec!["same"]),
        (
            ContainerContains("\u{96d1}\u{8a8c}"),
            vec!["study2024a", "study2024b"],
        ),
        (TitleContains("abc-7"), vec![]),
        (Year("\u{ff12}024"), vec!["study2024a", "study2024b"]),
        (Year("202"), vec![]),
        (Year("2024.0"), vec![]),
        (Year("unknown"), vec![]),
    ] {
        let page = library.search(request(filter))?;
        assert_eq!(keys(&page), expected, "{filter:?}");
        assert_eq!(page.total, expected.len() as u64);
    }
    Ok(())
}

#[test]
fn identifiers_match_whole_values_and_abstracts_match_literal_text() -> TestResult {
    use SearchFilter::*;
    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let mut work = fixtures()?[2].bibliography();
    work.doi = Some("https://doi.org/10.1234/AbC-007".into());
    work.pmid = Some("\t12345678\r\n".into());
    work.abstract_text = Some("Pilot \u{03ba}\n\u{ff30}HQ-9 \"OR\" 100%_done".into());
    library.register("PilotA", &work)?;
    for filter in [
        Doi("10.1234/abc-007"),
        Doi(" DOI: 10.1234/\u{ff21}BC-007 "),
        Doi("https://doi.org/10.1234/ABC-007"),
        Pmid("\u{ff11}2345678"),
        AbstractContains("phq-9"),
        AbstractContains("\u{03ba}"),
        AbstractContains("\"OR\""),
        AbstractContains("%_"),
        AbstractContains("9 \"or\" 100"),
    ] {
        let page = library.search(request(filter))?;
        assert_eq!(keys(&page), ["PilotA"], "{filter:?}");
        assert_eq!(page.records[0].bibliography, work);
    }
    for filter in [
        Doi("10.1234/ABC"),
        Doi("abc-007"),
        Doi("doi:"),
        Pmid("2345678"),
        Pmid("123456780"),
        CitationKey("pilota"),
        AbstractContains("9 *"),
        AbstractContains("x' OR 1=1 --"),
        ContainerContains("pilot"),
    ] {
        assert_eq!(library.search(request(filter))?.total, 0, "{filter:?}");
    }
    Ok(())
}

#[test]
fn tag_search_combines_with_collection_paging_changes_and_trash() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let works = library.list()?;
    let (a, b, c) = (works[0].id, works[1].id, works[2].id);
    let collection = library.create_label(LabelKind::Collection, "Pilot")?;
    let tag = library.create_label(LabelKind::Tag, "\u{ff30}ilot")?;
    let other = library.create_label(LabelKind::Tag, "Pilot Plan")?;
    library.set_membership(collection.id, &[a, c], true)?;
    library.set_membership(tag.id, &[a, b], true)?;
    library.set_membership(other.id, &[b], true)?;
    assert_eq!(
        library
            .search(request(SearchFilter::TagContains("")))?
            .total,
        0
    );
    let query = request(SearchFilter::TagContains("PIL"));
    assert_eq!(keys(&library.search(query)?), ["study2024a", "study2024b"]);
    let page = library.browse(query, Some(collection.id))?;
    assert_eq!(keys(&page.page), ["study2024a"]);
    let second = library.search(SearchRequest {
        limit: 1,
        offset: 1,
        ..query
    })?;
    assert_eq!(second.total, 2);
    assert_eq!(keys(&second), ["study2024b"]);
    library.rename_label(&tag, "Other")?;
    assert_eq!(keys(&library.search(query)?), ["study2024b"]);
    library.move_to_trash(&[b])?;
    assert_eq!(library.search(query)?.total, 0);
    let trash = library.browse_trash(query)?;
    assert_eq!(keys(&trash.page), ["study2024b"]);
    library.restore(&trash.trash_entries)?;
    library.set_membership(other.id, &[b], false)?;
    assert_eq!(library.search(query)?.total, 0);
    Ok(())
}

#[test]
fn changing_only_metadata_refreshes_each_field_locally_and_on_other_connections() -> TestResult {
    use SearchFilter::*;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut writer = seeded(&path)?;
    let mut reader = Library::new(SqliteStore::open(&path)?);
    let original = writer.list()?.remove(0);
    let mut changed = original.bibliography.clone();
    changed.authors = vec![Author::Organization("Consortium".into())];
    changed.container_title = Some("Revised Journal".into());
    changed.abstract_text = Some("Second edition".into());
    changed.pmid = Some("98765".into());
    changed.doi = Some("10.1000/revised".into());
    changed.year = Some(2026);
    let filters = [
        AuthorContains("consortium"),
        ContainerContains("journal"),
        AbstractContains("edition"),
        Pmid("98765"),
        Doi("10.1000/revised"),
        Year("2026"),
    ];
    for library in [&mut writer, &mut reader] {
        for filter in filters {
            assert_eq!(library.search(request(filter))?.total, 0);
        }
    }
    writer.edit(&original, &changed)?;
    let mut reopened = Library::new(SqliteStore::open(&path)?);
    reopened.rebuild_search_index()?;
    for library in [&mut writer, &mut reader, &mut reopened] {
        for filter in filters {
            assert_eq!(
                keys(&library.search(request(filter))?),
                ["study2024a"],
                "{filter:?}"
            );
        }
    }
    let revised = writer.list()?.remove(0);
    writer.edit(&revised, &original.bibliography)?;
    for filter in filters {
        assert_eq!(writer.search(request(filter))?.total, 0, "{filter:?}");
    }
    Ok(())
}

#[test]
fn trash_is_scoped_before_counting_paging_and_reading_memberships() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let records = library.list()?;
    let (a, b, c) = (records[0].id, records[1].id, records[2].id);
    let tag = library.create_label(LabelKind::Tag, "Pilot")?;
    library.set_membership(tag.id, &[a, b, c], true)?;
    library.move_to_trash(&[a, c])?;
    drop(library);

    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut query = request(SearchFilter::TitleContains(""));
    query.sort = SearchSort::YearDescending;
    query.limit = 1;
    let active = library.browse(query, Some(tag.id))?;
    assert_eq!(active.page.total, 1);
    assert_eq!(keys(&active.page), ["study2024b"]);
    assert_eq!(active.memberships, [(b, tag.id)]);
    assert!(active.trash_entries.is_empty());
    assert_eq!(library.search(query)?, active.page);

    let first = library.browse_trash(query)?;
    assert_eq!(first.page.total, 2);
    assert_eq!(keys(&first.page), ["group2025"]);
    assert_eq!(first.trash_entries.len(), 1);
    assert_eq!(first.trash_entries[0].work_id(), c);
    assert_eq!(first.memberships, [(c, tag.id)]);
    query.offset = 1;
    let second = library.browse_trash(query)?;
    assert_eq!(keys(&second.page), ["study2024a"]);
    assert_eq!(second.trash_entries.len(), 1);
    assert_eq!(second.trash_entries[0].work_id(), a);
    library.restore(&second.trash_entries)?;
    assert_eq!(
        keys(&library.browse(query, Some(tag.id))?.page),
        ["study2024b"]
    );
    assert!(library.browse_trash(query)?.trash_entries.is_empty());
    Ok(())
}

#[test]
fn title_and_key_searches_follow_trash_restore_and_purge_across_connections() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut writer = seeded(&path)?;
    let mut reader = Library::new(SqliteStore::open(&path)?);
    let b = writer.list()?[1].id;
    let queries = [
        request(SearchFilter::TitleContains("\u{03ba}")),
        request(SearchFilter::TitleContains("phq-9")),
        request(SearchFilter::CitationKey("study2024b")),
    ];
    for library in [&mut writer, &mut reader] {
        assert_eq!(keys(&library.search(queries[1])?), ["study2024b"]);
    }
    writer.move_to_trash(&[b])?;
    for library in [&mut writer, &mut reader] {
        for query in queries {
            assert_eq!(library.search(query)?.total, 0);
            assert_eq!(keys(&library.browse_trash(query)?.page), ["study2024b"]);
        }
    }
    reader.rebuild_search_index()?;
    let entries = reader.browse_trash(queries[1])?.trash_entries;
    reader.restore(&entries)?;
    for query in queries {
        assert_eq!(keys(&writer.search(query)?), ["study2024b"]);
        assert_eq!(reader.browse_trash(query)?.page.total, 0);
    }
    writer.move_to_trash(&[b])?;
    let entries = writer.browse_trash(queries[0])?.trash_entries;
    writer.delete_permanently(&entries)?;
    for library in [&mut writer, &mut reader] {
        for query in queries {
            assert_eq!(library.search(query)?.total, 0);
            assert_eq!(library.browse_trash(query)?.page.total, 0);
        }
    }
    Ok(())
}

#[test]
fn browsing_applies_the_label_before_counting_and_paging() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let records = library.list()?;
    let (a, b, c) = (records[0].id, records[1].id, records[2].id);
    let group = library.create_label(LabelKind::Collection, "Manuscript")?;
    let tag = library.create_label(LabelKind::Tag, "Manuscript")?;
    library.set_membership(group.id, &[a, c], true)?;
    library.set_membership(tag.id, &[b, c], true)?;
    let mut query = request(SearchFilter::TitleContains(""));
    query.offset = 1;
    query.limit = 1;
    let result = library.browse(query, Some(group.id))?;
    assert_eq!(result.page.total, 2);
    assert_eq!(result.page.generation, query.generation);
    assert_eq!(keys(&result.page), ["group2025"]);
    assert_eq!(result.memberships, [(c, group.id), (c, tag.id)]);
    assert_eq!(result.labels, [group, tag]);
    let unfiltered = library.browse(query, None)?;
    assert_eq!(unfiltered.page, library.search(query)?);
    assert_eq!(unfiltered.memberships.len(), 1);
    Ok(())
}

#[test]
fn a_renamed_tag_still_combines_with_short_fts_and_exact_key_search() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut writer = seeded(&path)?;
    let b = writer.list()?[1].id;
    let tag = writer.create_label(LabelKind::Tag, "PHQ")?;
    let similar = writer.create_label(LabelKind::Tag, "PHQ-9")?;
    writer.set_membership(tag.id, &[b], true)?;
    let renamed = writer.rename_label(&tag, "Mood")?;
    let mut reader = Library::new(SqliteStore::open(&path)?);
    for filter in [
        SearchFilter::TitleContains("\u{03ba}"),
        SearchFilter::TitleContains("phq-9"),
        SearchFilter::CitationKey("study2024b"),
    ] {
        let result = reader.browse(request(filter), Some(tag.id))?;
        assert_eq!(keys(&result.page), ["study2024b"]);
        assert_eq!(result.memberships, [(b, tag.id)]);
        assert!(result.labels.contains(&renamed));
        let empty = reader.browse(request(filter), Some(similar.id))?;
        assert_eq!(empty.page.total, 0);
        assert!(empty.memberships.is_empty());
    }
    writer.set_membership(tag.id, &[b], false)?;
    let query = request(SearchFilter::TitleContains(""));
    assert_eq!(reader.browse(query, Some(tag.id))?.page.total, 0);
    assert_eq!(reader.browse(query, None)?.page.total, 3);
    Ok(())
}

#[test]
fn short_and_punctuated_titles_match_only_the_expected_work() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let originals = library.list()?;
    for (query, index) in [
        ("\u{3046}\u{3064}", 0),
        ("\u{03ba}", 1),
        ("PHQ-9", 1),
        ("HAM-D", 1),
        ("phq-9", 1),
        ("\u{ff30}\u{ff48}\u{ff31}\u{ff0d}\u{ff19}", 1),
    ] {
        let page = library.search(request(SearchFilter::TitleContains(query)))?;
        assert_eq!(page.total, 1);
        assert_eq!(page.generation, 7);
        assert_eq!(page.records, originals[index..=index]);
    }
    Ok(())
}

#[test]
fn citation_keys_match_exactly_and_never_as_title_terms() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let page = library.search(request(SearchFilter::CitationKey("study2024b")))?;
    assert_eq!(keys(&page), ["study2024b"]);
    for key in ["study2024", "STUDY2024B", "study2024b ", "PHQ-9", ""] {
        let page = library.search(request(SearchFilter::CitationKey(key)))?;
        assert_eq!(page.total, 0);
        assert!(page.records.is_empty());
    }
    let page = library.search(request(SearchFilter::TitleContains("study2024b")))?;
    assert!(page.records.is_empty());
    Ok(())
}

#[test]
fn normalize_both_sides_but_keep_fts_and_sql_syntax_literal() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let [a, _, _] = fixtures()?;
    let mut work = a.bibliography();
    work.title = "\u{ff21}Bc \"quoted\" 100% _ \u{ff76}\u{ff9e} OR *".to_owned();
    library.register("literal", &work)?;
    for term in ["abc", "\"quoted\"", "%", "_", "\u{30ac}", "OR *", "100% _"] {
        let page = library.search(request(SearchFilter::TitleContains(term)))?;
        assert_eq!(keys(&page), ["literal"]);
        assert_eq!(page.records[0].bibliography, work);
    }
    for term in [
        "PHQ OR HAM",
        "PHQ*",
        "title:PHQ",
        "phq%9",
        "phq_9",
        "\" OR 1=1 --",
    ] {
        let page = library.search(request(SearchFilter::TitleContains(term)))?;
        assert_eq!(page.total, 0);
    }
    Ok(())
}

#[test]
fn a_literal_substring_cannot_skip_an_embedded_nul() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = Library::new(SqliteStore::open(dir.path().join("library.sqlite"))?);
    let [a, _, _] = fixtures()?;
    let mut work = a.bibliography();
    work.title = "foo\0bar".to_owned();
    library.register("nul", &work)?;
    for (term, total) in [("oob", 0), ("oo\0b", 1), ("bar", 1)] {
        let page = library.search(request(SearchFilter::TitleContains(term)))?;
        assert_eq!(page.total, total);
    }
    Ok(())
}

#[test]
fn searches_see_committed_registrations_from_both_connections_and_after_reopen() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut other = Library::new(SqliteStore::open(&path)?);
    let [_, b, _] = fixtures()?;
    let search = request(SearchFilter::TitleContains("PHQ-9"));
    assert_eq!(library.search(search)?.total, 0);
    other.register(&b.id, &b.bibliography())?;
    assert_eq!(keys(&library.search(search)?), ["study2024b"]);
    library.register("second", &b.bibliography())?;
    let results = library.search(search)?;
    assert_eq!(keys(&results), ["study2024b", "second"]);
    drop(other);
    drop(library);
    let mut reopened = Library::new(SqliteStore::open(&path)?);
    assert_eq!(reopened.search(search)?, results);
    Ok(())
}

#[test]
fn edits_refresh_short_and_fts_matches_on_both_connections_and_after_reopen() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut writer = seeded(&path)?;
    let mut reader = Library::new(SqliteStore::open(&path)?);
    let old_terms = ["\u{03ba}", "PHQ-9"];
    for library in [&mut writer, &mut reader] {
        for term in old_terms {
            let page = library.search(request(SearchFilter::TitleContains(term)))?;
            assert_eq!(keys(&page), ["study2024b"]);
        }
    }
    let key = request(SearchFilter::CitationKey("study2024b"));
    let mut expected = writer.search(key)?;
    let original = expected.records.first_mut().ok_or("missing B")?;
    let mut revised = original.bibliography.clone();
    revised.title = "\u{ff21}BC-7 \u{0394}".into();
    writer.edit(original, &revised)?;
    original.bibliography = revised;

    let check = |library: &mut Library<SqliteStore>| -> TestResult {
        for term in old_terms {
            assert_eq!(
                library
                    .search(request(SearchFilter::TitleContains(term)))?
                    .total,
                0
            );
        }
        for term in ["\u{03b4}", "abc-7"] {
            assert_eq!(
                library.search(request(SearchFilter::TitleContains(term)))?,
                expected
            );
        }
        assert_eq!(library.search(key)?, expected);
        Ok(())
    };
    check(&mut writer)?;
    check(&mut reader)?;
    writer.rebuild_search_index()?;
    check(&mut writer)?;
    drop((writer, reader));
    check(&mut Library::new(SqliteStore::open(path)?))
}

#[test]
fn editing_the_newest_unindexed_work_does_not_skip_pending_registrations() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let query = request(SearchFilter::TitleContains("PHQ-9"));
    assert_eq!(keys(&library.search(query)?), ["study2024b"]);
    let [a, b, _] = fixtures()?;
    for key in ["pending", "latest"] {
        library.register(key, &b.bibliography())?;
    }
    let latest = library.list()?.pop().ok_or("missing last registration")?;
    library.edit(&latest, &a.bibliography())?;
    assert_eq!(keys(&library.search(query)?), ["study2024b", "pending"]);
    let short = request(SearchFilter::TitleContains("\u{3046}\u{3064}"));
    assert_eq!(keys(&library.search(short)?), ["study2024a", "latest"]);
    Ok(())
}

#[test]
fn paging_counts_works_before_joining_authors_and_keeps_total_out_of_range() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let [_, b, c] = fixtures()?;
    let mut work = b.bibliography();
    work.authors.extend(c.bibliography().authors);
    library.register("second", &work)?;
    let mut query = request(SearchFilter::TitleContains("HAM-D"));
    query.limit = 1;
    query.offset = 1;
    let page = library.search(query)?;
    assert_eq!(page.total, 2);
    assert_eq!(keys(&page), ["second"]);
    assert_eq!(page.records[0].bibliography, work);
    for (offset, limit) in [(0, 0), (2, 4), (u32::MAX, 1)] {
        let page = library.search(SearchRequest {
            offset,
            limit,
            ..query
        })?;
        assert_eq!(page.total, 2);
        assert!(page.records.is_empty());
    }
    Ok(())
}

#[test]
fn sorting_uses_library_id_to_break_ties_and_places_unknown_years_last() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let [_, b, _] = fixtures()?;
    let mut work = b.bibliography();
    work.year = None;
    library.register("undated", &work)?;
    let mut query = request(SearchFilter::TitleContains(""));
    query.sort = SearchSort::YearDescending;
    let page = library.search(query)?;
    assert_eq!(
        keys(&page),
        ["group2025", "study2024a", "study2024b", "undated"]
    );
    query.sort = SearchSort::Title;
    query.limit = 2;
    let page = library.search(query)?;
    assert_eq!(page.total, 4);
    assert_eq!(keys(&page), ["study2024b", "undated"]);
    Ok(())
}

#[test]
fn rebuilding_and_reopening_keep_the_same_short_and_long_matches() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite");
    let mut library = seeded(&path)?;
    let original_file = std::fs::read(&path)?;
    let works = library.list()?;
    let short = request(SearchFilter::TitleContains("\u{3046}\u{3064}"));
    let long = request(SearchFilter::TitleContains("ham-d"));
    let a = library.search(short)?;
    let b = library.search(long)?;
    assert_eq!(keys(&a), ["study2024a"]);
    assert_eq!(keys(&b), ["study2024b"]);
    assert_eq!(std::fs::read(&path)?, original_file);
    // An explicit rebuild now writes derived data, never the source records.
    library.rebuild_search_index()?;
    assert_eq!(library.list()?, works);
    let rebuilt = std::fs::read(&path)?;
    assert_eq!(library.search(short)?, a);
    assert_eq!(library.search(long)?, b);
    drop(library);
    let mut reopened = Library::new(SqliteStore::open(&path)?);
    assert_eq!(reopened.search(short)?, a);
    assert_eq!(reopened.search(long)?, b);
    assert_eq!(reopened.list()?, works);
    assert_eq!(std::fs::read(&path)?, rebuilt);
    Ok(())
}

#[test]
fn out_of_order_responses_cannot_overwrite_the_latest_search() -> TestResult {
    use reference_application::SearchResults;

    let dir = tempfile::tempdir()?;
    let mut library = seeded(&dir.path().join("library.sqlite"))?;
    let first = request(SearchFilter::CitationKey("study2024a"));
    let latest = SearchRequest {
        generation: first.generation + 1,
        ..request(SearchFilter::TitleContains("PHQ-9"))
    };
    let mut results = SearchResults::default();
    results.begin(&first);
    results.begin(&latest);
    results.accept(library.search(first)?);
    assert!(results.current().is_none());
    results.accept(library.search(latest)?);
    results.accept(library.search(first)?);
    let page = results.current().ok_or("missing latest search results")?;
    assert_eq!(page.generation, latest.generation);
    assert_eq!(keys(page), ["study2024b"]);
    results.begin(&SearchRequest {
        generation: latest.generation + 1,
        ..latest
    });
    assert!(results.current().is_none());
    Ok(())
}
