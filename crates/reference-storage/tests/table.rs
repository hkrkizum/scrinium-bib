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
    let a_work = library.detail(a)?.ok_or("missing A")?;
    let b_work = library.detail(b)?.ok_or("missing B")?;
    let first = a_work.citation_key.public_id().ok_or("missing ID for A")?;
    let second = b_work.citation_key.public_id().ok_or("missing ID for B")?;
    assert_ne!(first, second);
    assert_eq!(library.list_keys(&[a, b, a])?, [first, second, first]);
    assert_eq!(
        library.detail(b)?.ok_or("missing detail")?.bibliography,
        bib
    );
    library.move_to_trash(&[b])?;
    assert_eq!(library.list_index(request, ListScope::Trash)?.ids, [b]);
    assert!(library.detail(b)?.is_none());
    assert!(library.list_keys(&[a, b]).is_err());
    assert_eq!(
        library.list_index(request, ListScope::Active(None))?.ids,
        [a]
    );
    Ok(())
}

#[test]
fn rows_keep_primary_pdf_role_and_work_level_publication_fields()
-> Result<(), Box<dyn std::error::Error>> {
    use reference_application::ListPdf;
    use reference_domain::MetadataField;
    use reference_storage::{AttachmentMode, AttachmentRole};
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let mut bib = Bibliography {
        kind: ReferenceKind::ConferencePaper,
        title: "Poster".into(),
        authors: vec![Author::Organization("Research Group".into())],
        year: None,
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: [
            ("volume", "09", None),
            ("issue", "1A", None),
            ("pages", "xv-xx", None),
            ("volume", "999", Some(0)),
            ("affiliation", "Lab", Some(0)),
        ]
        .into_iter()
        .map(|(name, value, author)| MetadataField {
            name: name.into(),
            value: value.into(),
            author,
        })
        .collect(),
    };
    let a = library.register("poster", &bib)?;
    bib.metadata.clear();
    let b = library.register("second", &bib)?;
    let rows = library.list_rows(&[a, b], false)?;
    assert_eq!(rows[0].kind, ReferenceKind::ConferencePaper);
    assert_eq!(rows[0].volume, "09");
    assert_eq!(rows[0].issue, "1A");
    assert_eq!(rows[0].pages, "xv-xx");
    assert!(rows[1].pages.is_empty() && rows[1].volume.is_empty() && rows[1].issue.is_empty());
    assert_eq!(rows[0].pdf, ListPdf::None);
    let mut store = SqliteStore::open(&db)?;
    store.import_attachment(a, dir.path(), "unresolved.pdf", AttachmentRole::Main)?;
    assert_eq!(library.list_rows(&[a], false)?[0].pdf, ListPdf::Unresolved);
    let source = dir.path().join("supplement.pdf");
    std::fs::write(&source, b"%PDF-1.5\n%%EOF\n")?;
    store.attach(
        a,
        &source,
        AttachmentRole::Supplement,
        AttachmentMode::External,
    )?;
    assert_eq!(library.list_rows(&[a], false)?[0].pdf, ListPdf::Supplement);
    store.attach(a, &source, AttachmentRole::Main, AttachmentMode::Managed)?;
    let rows = library.list_rows(&[a, b], false)?;
    assert_eq!(rows[0].pdf, ListPdf::Main);
    assert_eq!(rows[1].pdf, ListPdf::None);
    Ok(())
}

#[test]
fn key_lookup_honors_public_ids_even_when_another_label_claims_them()
-> Result<(), Box<dyn std::error::Error>> {
    use reference_application::PdfFilter;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut library = Library::new(SqliteStore::open(&db)?);
    let book = Bibliography {
        kind: ReferenceKind::Book,
        title: "Title".into(),
        authors: Vec::new(),
        year: None,
        container_title: None,
        doi: None,
        pmid: None,
        abstract_text: None,
        metadata: Vec::new(),
    };
    let a = library.register("Source", &book)?;
    let work = library.detail(a)?.ok_or("missing work")?;
    let id = work.citation_key.public_id().ok_or("no public ID")?;
    let b = library.register("Other", &book)?;
    let request = SearchRequest {
        filter: SearchFilter::CitationKey(id),
        sort: SearchSort::Registration,
        offset: 0,
        limit: 50,
        generation: 1,
    };
    let active = ListScope::Active(None);
    let batch = || SqliteStore::read_batch_index(&db, request, None, PdfFilter::All);
    assert_eq!(batch()?.ok_or("missing index")?.ids, [a]);
    let label = "\u{5c71}\u{7530}-2026";
    let other = library.detail(b)?.ok_or("missing other")?;
    library.edit_labeled(&work, &book, label)?;
    library.edit_labeled(&other, &book, id)?;

    for filter in [
        SearchFilter::CitationKey(id),
        SearchFilter::CitationKey("Source"),
        SearchFilter::CitationKey(label),
        SearchFilter::Advanced(&format!("key:{id}")),
        SearchFilter::Advanced(&format!("key:{label}")),
        SearchFilter::Advanced("NOT key:Other"),
        SearchFilter::Advanced(&format!("key:/^{label}$/")),
        SearchFilter::Advanced(&format!("any:{label}")),
    ] {
        assert_eq!(
            library
                .list_index(SearchRequest { filter, ..request }, active)?
                .ids,
            [a],
            "{filter:?}"
        );
    }
    let second = library.detail(b)?.ok_or("missing second")?;
    let external = second.citation_key.public_id().ok_or("no second ID")?;
    for query in [
        format!("key:/^{external}$/"),
        format!("any:/^{external}$/"),
        format!("any:{external}"),
        format!("NOT key:{id}"),
        format!("NOT key:{label}"),
    ] {
        assert_eq!(
            library
                .list_index(
                    SearchRequest {
                        filter: SearchFilter::Advanced(&query),
                        ..request
                    },
                    active
                )?
                .ids,
            [b],
            "{query}"
        );
    }
    library.move_to_trash(&[a])?;
    assert!(batch()?.ok_or("missing index")?.ids.is_empty());
    assert_eq!(library.list_index(request, ListScope::Trash)?.ids, [a]);
    Ok(())
}
