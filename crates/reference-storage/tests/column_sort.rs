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
    work.title = "\t ".into();
    let missing = library.register("Missing", &work)?;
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
        .filter(|e| e.work_id == a)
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
