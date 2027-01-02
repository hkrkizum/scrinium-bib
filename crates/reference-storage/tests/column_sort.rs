mod support;

use reference_application::{
    Library, ListScope, PdfFilter, SearchFilter, SearchRequest, SearchSort, SortColumn,
    SortDirection,
};
use reference_domain::{Author, LabelKind, MetadataField, ReferenceKind};
use reference_storage::{AttachmentMode, AttachmentRole, SqliteStore};
use support::{TestResult, fixtures};

fn request(sort: SearchSort) -> SearchRequest<'static> {
    SearchRequest {
        sort,
        filter: SearchFilter::TitleContains(""),
        offset: 0,
        limit: 50,
        generation: 1,
    }
}

#[test]
fn every_direction_agrees_across_pages_filtered_lists_and_batch() -> TestResult {
    use SortColumn::*;
    use SortDirection::*;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let fixture = &fixtures()?[0];
    let mut work = fixture.bibliography();
    let mut store = SqliteStore::open_existing(&path)?;
    let pdf = dir.path().join("test.pdf");
    std::fs::write(&pdf, b"%PDF-1.5\n%%EOF\n")?;
    let group = library.create_label(LabelKind::Collection, "A")?;
    let tag = library.create_label(LabelKind::Tag, "B")?;
    let shared = library.create_label(LabelKind::Tag, "A")?;
    let mut ids = Vec::new();
    for (key, word, n, kind, role) in [
        (
            "Bravo",
            "BRAVO",
            "10",
            ReferenceKind::JournalArticle,
            AttachmentRole::Main,
        ),
        (
            "Alpha",
            "\u{ff41}lpha",
            "02",
            ReferenceKind::Book,
            AttachmentRole::Supplement,
        ),
    ] {
        work.title = format!("{word} sample");
        work.authors = vec![
            if key == "Bravo" {
                Author::Person {
                    family: "Bravo".into(),
                    given: "Z".into(),
                }
            } else {
                Author::Organization(word.into())
            },
            Author::Organization("A".into()),
        ];
        work.kind = kind;
        work.container_title = Some(word.into());
        work.pmid = Some(n.into());
        work.year = Some(2000 + n.parse::<i32>()?);
        work.doi = Some(format!("10.1234/{key}"));
        work.metadata = ["volume", "issue", "pages"]
            .into_iter()
            .map(|name| MetadataField {
                name: name.into(),
                value: format!("S{n}-22"),
                author: None,
            })
            .collect();
        let id = library.register(key, &work)?;
        ids.push(id);
        store.attach(id, &pdf, role, AttachmentMode::External)?;
    }
    let (b, a) = (ids[0], ids[1]);
    library.set_membership(group.id, &ids, true)?;
    library.set_membership(shared.id, &ids, true)?;
    library.set_membership(tag.id, &[b], true)?;
    for column in SortColumn::ALL {
        for direction in [Ascending, Descending] {
            let mut expected = [a, b];
            if direction == Descending {
                expected.reverse();
            }
            let mut req = request(SearchSort::Column(column, direction));
            assert_eq!(
                library.list_index(req, ListScope::Active(None))?.ids,
                expected,
                "{column:?} {direction:?}"
            );
            req.filter = SearchFilter::TitleContains("sample");
            let scope = Some(group.id);
            assert_eq!(
                library.list_index(req, ListScope::Active(scope))?.ids,
                expected,
                "{column:?}"
            );
            assert_eq!(
                SqliteStore::read_batch_index(&path, req, scope, PdfFilter::All)?
                    .ok_or("too many")?
                    .ids,
                expected
            );
            assert_eq!(
                library
                    .browse(req, scope)?
                    .page
                    .records
                    .iter()
                    .map(|r| r.id)
                    .collect::<Vec<_>>(),
                expected
            );
            req.offset = 1;
            req.limit = 1;
            assert_eq!(library.browse(req, scope)?.page.records[0].id, expected[1]);
        }
    }
    assert_eq!(
        library
            .list_index(request(SearchSort::Title), ListScope::Active(None))?
            .ids,
        [b, a]
    );
    library.move_to_trash(&ids)?;
    assert_eq!(
        library
            .list_index(
                request(SearchSort::Column(Title, Ascending)),
                ListScope::Trash
            )?
            .ids,
        [a, b]
    );
    Ok(())
}

#[test]
fn missing_values_are_last_even_in_reverse_and_equal_values_keep_id_order() -> TestResult {
    use SortColumn::*;
    let dir = tempfile::tempdir()?;
    let mut library = Library::new(SqliteStore::open(dir.path().join("library"))?);
    let fixture = &fixtures()?[0];
    let mut work = fixture.bibliography();
    work.authors.clear();
    work.year = None;
    work.metadata.clear();
    work.doi = None;
    work.pmid = None;
    work.container_title = Some("  ".into());
    let missing = library.register(&fixture.id, &work)?;
    let group = library.create_label(LabelKind::Collection, "A")?;
    library.set_membership(group.id, &[missing], true)?;
    work.authors.push(Author::Organization("Group".into()));
    work.year = Some(1999);
    work.pmid = Some("0002".into());
    work.metadata.push(MetadataField {
        name: "volume".into(),
        value: "S12345678901234567891234567890".into(),
        author: None,
    });
    work.container_title = Some("Example".into());
    let a = library.register("First", &work)?;
    work.authors.push(Author::Organization("Coauthor".into()));
    work.pmid = Some("2".into());
    let b = library.register("Second", &work)?;
    let tag = library.create_label(LabelKind::Tag, "Z")?;
    library.set_membership(tag.id, &[a, b], true)?;
    for column in [Year, Lead, Publication, Volume, Tag, Pmid] {
        for direction in [SortDirection::Ascending, SortDirection::Descending] {
            let req = request(SearchSort::Column(column, direction));
            assert_eq!(
                library.list_index(req, ListScope::Active(None))?.ids,
                [a, b, missing],
                "{column:?} {direction:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn title_blanks_never_lead_and_edit_rebuild_and_restore_refresh_order() -> TestResult {
    use SortColumn::*;
    use SortDirection::*;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = fixtures()?[0].bibliography();
    // Historic imports may lack titles. New registrations reject blank titles.
    let missing = library.register("Missing", &work)?;
    rusqlite::Connection::open(&path)?.execute(
        "UPDATE works SET title = ?1 WHERE id = ?2",
        rusqlite::params!["\t ", missing.0],
    )?;
    work.title = "Zulu".into();
    work.container_title = Some("Zulu".into());
    work.authors = vec![Author::Organization("Zulu".into())];
    let z = library.register("First", &work)?;
    work.title = "Alpha".into();
    work.container_title = Some("Alpha".into());
    work.authors = vec![Author::Organization("Alpha".into())];
    let a = library.register("Second", &work)?;
    let scope = ListScope::Active(None);
    assert_eq!(
        library
            .list_index(request(SearchSort::Column(Title, Ascending)), scope)?
            .ids,
        [a, z, missing]
    );
    assert_eq!(
        library
            .list_index(request(SearchSort::Column(Title, Descending)), scope)?
            .ids,
        [z, a, missing]
    );
    library.move_to_trash(&[missing])?;
    let original = library.detail(z)?.ok_or("work")?;
    work.title = "A".into();
    work.container_title = Some("A".into());
    work.authors = vec![Author::Organization("A".into())];
    library.edit(&original, &work)?;
    library.move_to_trash(&[a])?;
    let entries = library
        .browse_trash(request(SearchSort::Registration))?
        .trash_entries
        .into_iter()
        .filter(|e| e.work_id() == a)
        .collect::<Vec<_>>();
    library.restore(&entries)?;
    for column in [Title, Lead, Publication] {
        let req = request(SearchSort::Column(column, Ascending));
        assert_eq!(library.list_index(req, scope)?.ids, [z, a]);
        library.rebuild_search_index()?;
        assert_eq!(library.list_index(req, scope)?.ids, [z, a]);
    }
    Ok(())
}

#[test]
fn pdf_status_uses_best_attachment_and_preserves_unresolved_when_filtering() -> TestResult {
    use SortColumn::*;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let work = fixtures()?[0].bibliography();
    let empty = library.register("Empty", &work)?;
    let unresolved = library.register("Unresolved", &work)?;
    let other = library.register("Other", &work)?;
    let supplement = library.register("Supplement", &work)?;
    let main = library.register("Main", &work)?;
    rusqlite::Connection::open(&path)?.execute(
        "INSERT INTO attachments(work_id,role,mode,name,origin) VALUES (?1,'main','managed','paper.pdf','paper.pdf')",
        [unresolved.0],
    )?;
    let pdf = dir.path().join("file.pdf");
    std::fs::write(&pdf, b"%PDF-1.5\n%%EOF\n")?;
    let mut store = SqliteStore::open_existing(&path)?;
    for (id, role) in [
        (main, AttachmentRole::Main),
        (main, AttachmentRole::Supplement),
        (supplement, AttachmentRole::Supplement),
        (other, AttachmentRole::Other),
    ] {
        store.attach(id, &pdf, role, AttachmentMode::External)?;
    }
    std::fs::remove_file(pdf)?;
    let scope = ListScope::Active(None);
    let mut req = request(SearchSort::Registration.toggle(Pdf));
    assert_eq!(
        library.list_index(req, scope)?.ids,
        [main, supplement, other, unresolved, empty]
    );
    assert_eq!(
        library
            .filtered_list_index(req, scope, PdfFilter::Without)?
            .ids,
        [unresolved, empty]
    );
    req.sort = req.sort.toggle(Pdf);
    assert_eq!(
        library.list_index(req, scope)?.ids,
        [unresolved, other, supplement, main, empty]
    );
    Ok(())
}

#[test]
fn multiple_rules_break_ties_across_pages_scopes_batches_and_external_edits() -> TestResult {
    use SortColumn::*;
    use SortDirection::*;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = fixtures()?[0].bibliography();
    work.metadata.clear();
    let mut ids = Vec::new();
    let group = library.create_label(LabelKind::Collection, "Chosen")?;
    for (key, year, lead, title) in [
        ("A", Some(2024), Some("Alpha"), "Apple"),
        ("B", Some(2024), Some("ALPHA"), "Zulu"),
        ("C", Some(2024), Some("Beta"), "Zulu"),
        ("D", Some(2025), None, "Older"),
        ("E", None, Some("Alpha"), "Zulu"),
        ("F", Some(2024), None, "Last"),
        ("G", Some(2024), Some("alpha"), "ZULU"),
        ("H", None, Some("Alpha"), "Apple"),
    ] {
        work.title = format!("Study {title}");
        work.authors = lead
            .into_iter()
            .map(|n| Author::Organization(n.into()))
            .collect();
        work.year = year;
        ids.push(library.register(key, &work)?);
    }
    let [a, b, c, d, e, f, g, h] = ids.as_slice() else {
        return Err("setup".into());
    };
    let order =
        SearchSort::from_rules(&[(Year, Descending), (Lead, Ascending), (Title, Descending)])
            .ok_or("invalid rules")?;
    let mut req = request(order);
    let expected = [*d, *b, *g, *a, *c, *f, *e, *h];
    let scope = ListScope::Active(None);
    assert_eq!(library.list_index(req, scope)?.ids, expected);
    let mut page = Vec::new();
    req.limit = 2;
    for offset in [0, 2, 4, 6] {
        req.offset = offset;
        page.extend(library.search(req)?.records.iter().map(|r| r.id));
    }
    assert_eq!(page, expected);
    library.set_membership(group.id, &ids[..7], true)?;
    req = request(order);
    req.filter = SearchFilter::Advanced("title:study");
    let group_scope = ListScope::Active(Some(group.id));
    assert_eq!(
        library
            .filtered_list_index(req, group_scope, PdfFilter::Without)?
            .ids,
        expected[..7]
    );
    assert_eq!(
        SqliteStore::read_batch_index(&path, req, Some(group.id), PdfFilter::Without)?
            .ok_or("too many")?
            .ids,
        expected[..7]
    );
    req.limit = 2;
    req.offset = 2;
    assert_eq!(
        library
            .browse(req, Some(group.id))?
            .page
            .records
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        [*g, *a]
    );

    // The first rule does not use the search index. Secondary keys still need
    // to synchronize an edit made outside the app before sorting.
    rusqlite::Connection::open(&path)?.execute(
        "UPDATE authors SET organization='Aardvark' WHERE work_id=?1",
        [c.0],
    )?;
    req = request(order);
    assert_eq!(
        library.list_index(req, scope)?.ids,
        [*d, *c, *b, *g, *a, *f, *e, *h]
    );
    req.sort = SearchSort::from_rules(&[(Lead, Ascending), (Year, Descending), (Title, Ascending)])
        .ok_or("invalid rules")?;
    assert_eq!(
        library.list_index(req, scope)?.ids,
        [*c, *a, *b, *g, *h, *e, *d, *f]
    );
    library.move_to_trash(&ids)?;
    req.sort = order;
    let trash = library.browse_trash(req)?;
    assert_eq!(
        trash.page.records.iter().map(|r| r.id).collect::<Vec<_>>(),
        [*d, *c, *b, *g, *a, *f, *e, *h]
    );
    assert_eq!(
        library.list_index(req, ListScope::Trash)?.ids,
        [*d, *c, *b, *g, *a, *f, *e, *h]
    );
    Ok(())
}

#[test]
fn all_thirteen_columns_can_be_combined_including_a_natural_number_and_a_missing_primary()
-> TestResult {
    use SortColumn::*;
    use SortDirection::*;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = fixtures()?[0].bibliography();
    let mut add = |key: &str, volume: &str| {
        work.metadata = vec![MetadataField {
            name: "volume".into(),
            value: volume.into(),
            author: None,
        }];
        library.register(key, &work)
    };
    let ten = add("Ten", "S10")?;
    let two = add("A", "S02")?;
    let other = add("B", "S2")?;
    let mut rules = SortColumn::ALL.map(|col| (col, Ascending));
    rules.iter_mut().find(|rule| rule.0 == Key).ok_or("key")?.1 = Descending;
    let req = request(SearchSort::from_rules(&rules).ok_or("all columns")?);
    let expected = [other, two, ten];
    assert_eq!(
        library.list_index(req, ListScope::Active(None))?.ids,
        expected
    );
    assert_eq!(
        library
            .search(req)?
            .records
            .iter()
            .map(|r| r.id)
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        SqliteStore::read_batch_index(&path, req, None, PdfFilter::All)?
            .ok_or("too many")?
            .ids,
        expected
    );
    Ok(())
}

#[test]
fn compound_order_uses_narrow_keys_and_rechecks_external_edits() -> TestResult {
    use SortColumn::*;
    use SortDirection::*;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("sort.sqlite3");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let db = rusqlite::Connection::open(&path)?;
    db.execute_batch("WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<2100)
        INSERT INTO works(citation_key,kind,title,year) SELECT printf('k%05d',i),'report',printf('Study %05d',i),2000+i%21 FROM n;")?;
    let order =
        SearchSort::from_rules(&[(Lead, Ascending), (Year, Descending), (Title, Ascending)])
            .ok_or("invalid sort")?;
    let sorted = library.list_index(request(order), ListScope::Active(None))?;
    assert_eq!(sorted.ids.len(), 2100);
    assert_eq!(sorted.ids[0].0, 20);
    let names = db.query_row(
        "SELECT count(*) FROM sqlite_schema WHERE type='index' AND name IN ('search_sort_compact','search_sort_id_year')",
        [],
        |r| r.get::<_, i64>(0),
    )?;
    assert_eq!(names, 2);
    db.execute_batch("UPDATE works SET title='Aardvark' WHERE id=41")?;
    assert_eq!(
        library
            .list_index(request(order), ListScope::Active(None))?
            .ids[0]
            .0,
        41
    );
    db.execute_batch("UPDATE works SET year=2030 WHERE id=7")?;
    assert_eq!(
        library
            .list_index(request(order), ListScope::Active(None))?
            .ids[0]
            .0,
        7
    );
    Ok(())
}
