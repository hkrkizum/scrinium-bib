use reference_application::{Library, ListScope, SearchFilter, SearchRequest, SearchSort};
use reference_domain::{Author, Bibliography, ReferenceKind};
use reference_storage::SqliteStore;

#[test]
fn dense_rows_follow_sort_and_filter_but_load_heavy_detail_separately()
-> Result<(), Box<dyn std::error::Error>> {
    let file = tempfile::NamedTempFile::new()?;
    let mut library = Library::new(SqliteStore::open(file.path())?);
    let mut bib = Bibliography {
        kind: ReferenceKind::Book,
        title: "Second".into(),
        authors: vec![
            Author::Organization("First group".into()),
            Author::Organization("Second group".into()),
        ],
        year: Some(2024),
        container_title: None,
        doi: None,
        pmid: Some("001".into()),
        abstract_text: Some("large".repeat(100_000)),
        metadata: Vec::new(),
    };
    let a = library.register("A", &bib)?;
    bib.title = "First".into();
    let b = library.register("B", &bib)?;
    let request = SearchRequest {
        filter: SearchFilter::TitleContains(""),
        sort: SearchSort::Title,
        offset: 0,
        limit: 50,
        generation: 1,
    };
    let index = library.list_index(request, ListScope::Active(None))?;
    assert_eq!(index.ids, [b, a]);
    let rows = library.list_rows(&index.ids, false)?;
    assert_eq!(rows[0].author, "First group");
    assert_eq!(rows[1].id, a);
    assert_eq!(rows[1].pmid, "001");
    assert_eq!(library.list_keys(&[a, b])?, ["A", "B"]);
    assert_eq!(
        library.detail(b)?.ok_or("missing detail")?.bibliography,
        bib
    );
    library.move_to_trash(&[b])?;
    assert_eq!(library.list_index(request, ListScope::Trash)?.ids, [b]);
    assert!(library.detail(b)?.is_none());
    assert_eq!(
        library.list_index(request, ListScope::Active(None))?.ids,
        [a]
    );
    Ok(())
}
