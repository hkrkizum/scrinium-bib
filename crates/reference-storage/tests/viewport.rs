mod support;

use reference_application::{Library, PdfFilter, SearchFilter, SearchRequest, SearchSort};
use reference_domain::LabelKind;
use reference_storage::{AttachmentMode, AttachmentRole, SqliteStore};
use support::{TestResult, fixtures};

fn batch(filter: SearchFilter<'_>, limit: u32) -> SearchRequest<'_> {
    SearchRequest {
        filter,
        sort: SearchSort::Title,
        offset: 50,
        limit,
        generation: 2,
    }
}

#[test]
fn batch_is_ordered_complete_and_reads_only_committed_active_members() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = fixtures()?[0].bibliography();
    work.title = "Moon river".into();
    let a = library.register("Moon1", &work)?;
    work.title = "Moon bridge".into();
    let b = library.register("Moon2", &work)?;
    let c = library.register("Moon3", &work)?;
    let d = library.register("Moon4", &work)?;
    let label = library.create_label(LabelKind::Collection, "Field")?;
    library.set_membership(label.id, &[a, b, c], true)?;
    library.move_to_trash(&[c])?;
    let pdf = dir.path().join("moon.pdf");
    std::fs::write(&pdf, b"%PDF-1.5\n%%EOF\n")?;
    SqliteStore::open_existing(&path)?.attach(
        b,
        &pdf,
        AttachmentRole::Main,
        AttachmentMode::External,
    )?;

    let writer = rusqlite::Connection::open(&path)?;
    writer.execute_batch(
        "BEGIN IMMEDIATE; DELETE FROM work_labels; UPDATE works SET title='Draft'",
    )?;
    let read = |filter, limit, pdf| {
        SqliteStore::read_batch_index(&path, batch(filter, limit), Some(label.id), pdf)
    };
    let filter = SearchFilter::Advanced("(title:/(?i)^moon/ OR title:Sun) AND NOT title:Draft");
    let all = read(filter, 2, PdfFilter::All)?.ok_or("too many")?;
    assert_eq!(all.ids, [b, a]);
    assert!(!all.ids.contains(&d));
    assert_eq!(all.labels, std::slice::from_ref(&label));
    assert!(read(filter, 1, PdfFilter::All)?.is_none());
    assert_eq!(
        read(filter, 1, PdfFilter::With)?.ok_or("too many")?.ids,
        [b]
    );
    assert_eq!(
        read(SearchFilter::TitleContains("moon"), 1, PdfFilter::Without)?
            .ok_or("too many")?
            .ids,
        [a]
    );
    assert!(
        read(SearchFilter::TitleContains("unknown"), 0, PdfFilter::All)?
            .ok_or("too many")?
            .ids
            .is_empty()
    );
    writer.execute_batch("ROLLBACK")?;
    Ok(())
}

#[test]
fn batch_never_creates_or_repairs_a_library_or_widens_an_invalid_query() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library.sqlite3");
    let read = |expr| {
        SqliteStore::read_batch_index(
            &path,
            batch(SearchFilter::Advanced(expr), 10),
            None,
            PdfFilter::All,
        )
    };
    assert!(read("title:Moon").is_err());
    assert!(!path.exists());
    let mut library = Library::new(SqliteStore::open(&path)?);
    let item = &fixtures()?[0];
    library.register(&item.id, &item.bibliography())?;
    assert!(read("year:not-a-year").is_err());
    let other = rusqlite::Connection::open(&path)?;
    other.execute("UPDATE works SET title='Moon'", [])?;
    let stale = std::fs::read(&path)?;
    assert!(read("title:Moon").is_err());
    assert_eq!(std::fs::read(&path)?, stale);
    Ok(())
}

#[test]
fn publication_seal_includes_order_aliases_metadata_and_active_membership() -> TestResult {
    use reference_domain::{Author, MetadataField};
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("papers");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = fixtures()?[0].bibliography();
    let a = library.register("A", &work)?;
    let b = library.register("B", &work)?;
    let reader = SqliteStore::reader(&path)?;
    let (records, original) = reader.versioned_selection(&[b, a, b])?;
    assert_eq!(records.iter().map(|r| r.id).collect::<Vec<_>>(), [b, a, b]);
    assert_eq!(reader.selection_stamp(&[b, a, b])?, original);
    assert_ne!(reader.selection_stamp(&[a, b, b])?, original);
    assert_ne!(reader.selection_stamp(&[b, a])?, original);
    let previous = reader.selection_stamp(&[a])?;
    work.authors
        .push(Author::Organization("Research Group".into()));
    library.edit(&records[1], &work)?;
    let (current, author) = reader.versioned_selection(&[a])?;
    assert_ne!(previous, author);
    work.metadata.push(MetadataField {
        name: "url".into(),
        value: "https://example.org/new".into(),
        author: None,
    });
    library.edit(&current[0], &work)?;
    assert_ne!(reader.selection_stamp(&[a])?, author);
    library.move_to_trash(&[b])?;
    assert!(reader.selection_stamp(&[b, a, b]).is_err());
    assert!(reader.versioned_selection(&[b, a, b]).is_err());
    Ok(())
}
