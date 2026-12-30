mod support;

use reference_application::{Library, ReferenceStore, RegistrationError, TrashEntry};
use reference_domain::{Author, Bibliography, CitationKey, Reference, ReferenceId};
use reference_import::Format;
use reference_storage::{
    AttachmentMode as Mode, AttachmentRole as Role, SqliteStore,
    naming::{key_stem, register, valid_key_template, valid_pdf_template},
    transfer::{self, Action, Status},
};
use std::{fs, sync::atomic::AtomicBool};
use support::{TestResult, fixtures};

#[test]
fn registration_retries_generated_keys_only_on_conflict() -> TestResult {
    struct Reservations<'a>(&'a mut Vec<String>);

    impl ReferenceStore for Reservations<'_> {
        type Error = std::io::Error;

        fn insert(
            &mut self,
            key: &CitationKey,
            _work: &Bibliography,
        ) -> Result<Option<ReferenceId>, Self::Error> {
            self.0.push(key.as_str().to_owned());
            match key.as_str() {
                "Group" | "Group-2" => Ok(None),
                "Group-3" => Ok(Some(ReferenceId(42))),
                _ => Err(std::io::Error::other("insert failed")),
            }
        }

        fn list(&self) -> Result<Vec<Reference>, Self::Error> {
            Err(std::io::Error::other("registration must use atomic insert"))
        }
    }

    let mut attempts = Vec::new();
    let mut library = Library::new(Reservations(&mut attempts));
    let mut work = fixtures()?[0].bibliography();
    work.title = "Group".into();
    assert_eq!(
        register(&mut library, "", &work, "{title}")?,
        ReferenceId(42)
    );
    assert!(matches!(
        register(&mut library, "Group", &work, "{title}"),
        Err(RegistrationError::DuplicateCitationKey)
    ));
    work.title = "Unavailable".into();
    assert!(matches!(
        register(&mut library, "", &work, "{title}"),
        Err(RegistrationError::Storage(_))
    ));
    assert_eq!(
        attempts,
        ["Group", "Group-2", "Group-3", "Group", "Unavailable"]
    );
    Ok(())
}

#[test]
fn templates_are_bounded_and_reject_unknown_fields_and_paths() -> TestResult {
    for invalid in [
        "",
        "literal",
        "{author",
        "author}",
        "{{year}}",
        "{missing}",
        "../{title}",
        "{title}\\{year}",
        "{doi}\n",
        "C:{year}",
        "{key}..{original}",
    ] {
        assert!(!valid_key_template(invalid), "{invalid}");
        assert!(!valid_pdf_template(invalid), "{invalid}");
    }
    assert!(!valid_key_template("{key}"));
    assert!(!valid_key_template("{original}"));
    assert!(!valid_pdf_template(&"{year}".repeat(22)));
    assert!(valid_pdf_template("{key} ({year}) - {original}.pdf"));
    let mut work = fixtures()?[0].bibliography();
    work.authors = vec![Author::Person {
        family: "Adams".into(),
        given: "A".into(),
    }];
    work.title = "  (One) : trial ".into();
    work.pmid = Some("002345".into());
    assert_eq!(
        key_stem("{author}{year}-{titleword}-{pmid}", &work).as_deref(),
        Some("Adams2024-One-002345")
    );
    work.authors.clear();
    work.year = None;
    assert_eq!(key_stem("{author}{year}", &work).as_deref(), Some("anonnd"));
    work.authors
        .push(Author::Organization("Lab/Co: West".into()));
    assert_eq!(key_stem("{author}", &work).as_deref(), Some("Lab-Co-West"));
    assert!(key_stem("{missing}", &work).is_none());
    Ok(())
}

#[test]
fn only_missing_keys_generate_and_active_trashed_and_retired_keys_stay_reserved() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let mut library = Library::new(SqliteStore::open(&path)?);
    let mut work = fixtures()?[0].bibliography();
    work.authors = vec![Author::Organization("Group".into())];
    let first = register(&mut library, "Group2024", &work, "{title}")?;
    register(&mut library, "", &work, "{author}{year}")?;
    library.move_to_trash(&[first])?;
    register(&mut library, "", &work, "{author}{year}")?;
    library.delete_permanently(&[TrashEntry {
        work_id: first,
        id: 1,
    }])?;
    register(&mut library, "", &work, "{author}{year}")?;
    register(&mut library, "Original:2024/A", &work, "{title}")?;
    assert!(matches!(
        register(&mut library, "Group2024-2", &work, "{year}"),
        Err(RegistrationError::DuplicateCitationKey)
    ));
    assert!(matches!(
        register(&mut library, " ", &work, "{year}"),
        Err(RegistrationError::InvalidCitationKey)
    ));
    let rows = Library::new(SqliteStore::open(path)?).list()?;
    assert_eq!(
        rows.iter()
            .map(|row| row.citation_key.as_str())
            .collect::<Vec<_>>(),
        [
            "Group2024-2",
            "Group2024-3",
            "Group2024-4",
            "Original:2024/A"
        ]
    );
    Ok(())
}

#[test]
fn imports_reserve_batch_keys_without_changing_supplied_or_reimported_keys() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("records.ris");
    let store = SqliteStore::open(&db)?;
    fs::write(
        &file,
        "TY  - JOUR\nTI  - One\nAU  - Adams, A\nPY  - 2024\nER  -\nTY  - JOUR\nTI  - Two\nAU  - Adams, B\nPY  - 2024\nER  -\n",
    )?;
    let preview = |template| {
        transfer::preview_named(
            &db,
            &file,
            Format::Ris,
            "source",
            None,
            template,
            "{original}",
        )
    };
    let plan = preview("{author}{year}")?;
    assert_eq!(plan.rows[0].key, "Adams2024");
    assert_eq!(plan.rows[1].key, "Adams2024-2");
    let cancel = AtomicBool::new(false);
    transfer::apply(&db, &plan, &[Action::Insert; 2], &cancel, |_| {})?;
    let repeated = preview("{title}")?;
    for (old, next) in plan.rows.iter().zip(&repeated.rows) {
        assert_eq!(next.status, Status::Existing);
        assert_eq!(old.key, next.key);
    }
    let bib = dir.path().join("third.bib");
    fs::write(&bib, "@article{Chosen-Key:3,title={Three}}")?;
    let supplied = transfer::preview_named(
        &db,
        &bib,
        Format::BibTex,
        "source",
        None,
        "{year}",
        "{original}",
    )?;
    assert_eq!(supplied.rows[0].key, "Chosen-Key:3");
    transfer::apply(&db, &supplied, &[Action::Insert], &cancel, |_| {})?;
    assert_eq!(store.list()?[2].citation_key.as_str(), "Chosen-Key:3");
    Ok(())
}

#[test]
fn named_pdfs_have_portable_unique_labels_originals_and_opaque_paths() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let mut store = SqliteStore::open(&db)?;
    let mut work = fixtures()?[0].bibliography();
    work.title = "CON".into();
    let key = CitationKey::new("..//study:2024?").ok_or("invalid key")?;
    let id = store.insert(&key, &work)?.ok_or("duplicate")?;
    let pdf = dir.path().join("Article (v1).PDF");
    fs::write(&pdf, b"%PDF-1.5\n")?;
    let first = store.attach_named(id, &pdf, Role::Main, Mode::Managed, "{key}.pdf")?;
    let second = store.attach_named(id, &pdf, Role::Main, Mode::Managed, "{key}")?;
    let ext = store.attach_named(id, &pdf, Role::Other, Mode::External, "{title}")?;
    assert_eq!(first.name, "study-2024.pdf");
    assert_eq!(second.name, "study-2024-2.pdf");
    assert_eq!(ext.name, "_CON.pdf");
    assert_ne!(first.path, second.path);
    assert!(
        first
            .path
            .file_name()
            .and_then(|a| a.to_str())
            .is_some_and(|s| s.starts_with("pdf-") && s.len() == 32)
    );
    assert_eq!(ext.path, pdf);
    let names = SqliteStore::open(&db)?.attachments(id)?;
    assert_eq!(names, [first, second, ext]);
    assert!(names.iter().all(|f| f.original_name == "Article (v1).PDF"));
    assert_eq!(fs::read(&pdf)?, b"%PDF-1.5\n");
    assert!(
        store
            .attach_named(id, &pdf, Role::Other, Mode::Managed, "../{key}")
            .is_err()
    );
    assert_eq!(store.attachments(id)?.len(), 3);
    Ok(())
}

#[test]
fn unicode_names_ignore_case_and_never_split_multibyte_characters() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let mut store = SqliteStore::open(&db)?;
    let [a, b, ..] = fixtures()?;
    let mut work = a.bibliography();
    work.title = "\u{c9}TUDE".into();
    let id = store
        .insert(&CitationKey::new(&a.id).ok_or("bad key")?, &work)?
        .ok_or("duplicate")?;
    work.title = "\u{e9}tude".into();
    let other = store
        .insert(&CitationKey::new(&b.id).ok_or("bad key")?, &work)?
        .ok_or("duplicate")?;
    let path = dir.path().join("paper.pdf");
    fs::write(&path, b"%PDF-1.5\n")?;
    let first = store.attach_named(id, &path, Role::Main, Mode::Managed, "{title}")?;
    let next = store.attach_named(other, &path, Role::Main, Mode::Managed, "{title}")?;
    assert_eq!(next.name, "\u{e9}tude-2.pdf");
    let revised = store.relink_attachment(first.id, &path)?;
    assert_eq!(revised.name, first.name);
    assert_eq!(revised.original_name, first.original_name);
    let mut reference = store.list()?.remove(0);
    reference.bibliography.title = a.bibliography().title.repeat(40);
    let long = reference_storage::naming::pdf_name("{title}", &reference, "ignored.pdf")
        .ok_or("invalid template")?;
    assert!(long.len() <= 184 && long.ends_with(".pdf"));
    Ok(())
}

#[test]
fn relinking_a_pdf_preserves_even_an_unchanged_original_label() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut store = SqliteStore::open(dir.path().join("library"))?;
    let [a, ..] = fixtures()?;
    let id = store
        .insert(
            &CitationKey::new(&a.id).ok_or("bad key")?,
            &a.bibliography(),
        )?
        .ok_or("duplicate")?;
    let path = dir.path().join("paper.pdf");
    let moved = dir.path().join("replacement.pdf");
    fs::write(&path, b"%PDF-1.5\n")?;
    let original = store.attach_named(id, &path, Role::Main, Mode::External, "{original}")?;
    fs::rename(path, &moved)?;
    let relinked = store.relink_attachment(original.id, &moved)?;
    assert_eq!(relinked.path, moved);
    assert_eq!(relinked.name, "paper.pdf");
    assert_eq!(relinked.original_name, "paper.pdf");
    Ok(())
}

#[test]
fn imported_pdf_retry_preserves_names_and_raw_basenames_after_template_change() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("record.ris");
    let store = SqliteStore::open(&db)?;
    fs::write(
        &file,
        "TY  - JOUR\nTI  - First Study\nAU  - Smith, A\nPY  - 2024\nL1  - main.pdf\nL1  - extra.pdf\nER  -\n",
    )?;
    fs::write(dir.path().join("main.pdf"), b"%PDF-1.5\n")?;
    let preview = |rule| {
        transfer::preview_named(
            &db,
            &file,
            Format::Ris,
            "import",
            Some(dir.path()),
            "{author}{year}",
            rule,
        )
    };
    let cancel = AtomicBool::new(false);
    let report = transfer::apply(&db, &preview("{key}")?, &[Action::Insert], &cancel, |_| {})?;
    assert_eq!((report.attached, report.missing), (1, 1));
    let id = store.list()?[0].id;
    let before = store.attachments(id)?;
    assert_eq!(before[0].name, "Smith2024.pdf");
    assert_eq!(before[0].original_name, "main.pdf");
    assert_eq!(before[1].name, "Smith2024-2.pdf");
    assert_eq!(before[1].original_name, "extra.pdf");
    fs::write(dir.path().join("extra.pdf"), b"%PDF-1.6\n")?;
    let retried = transfer::apply(
        &db,
        &preview("{titleword}")?,
        &[Action::Keep],
        &cancel,
        |_| {},
    )?;
    assert_eq!((retried.attached, retried.missing), (2, 0));
    let after = store.attachments(id)?;
    assert_eq!(before[0], after[0]);
    assert_eq!(before[1].name, after[1].name);
    assert_eq!(before[1].id, after[1].id);
    Ok(())
}

#[test]
fn japanese_rules_produce_stable_ascii_keys_without_renaming_pdf_labels() -> TestResult {
    let mut work = fixtures()?[0].bibliography();
    let family = "\u{5c71}\u{7530}";
    work.authors = vec![Author::Organization(family.into())];
    let rule = "{author}{year}";
    let stem = key_stem(rule, &work).ok_or("missing key")?;
    assert_eq!(stem, "ref2024x66d8055c0b");
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let mut library = Library::new(SqliteStore::open(&path)?);
    register(&mut library, "", &work, rule)?;
    register(&mut library, "", &work, rule)?;
    register(&mut library, family, &work, rule)?;
    let rows = library.list()?;
    assert_eq!(rows[0].citation_key.as_str(), stem);
    assert_eq!(rows[1].citation_key.as_str(), format!("{stem}n2"));
    assert_eq!(rows[2].citation_key.as_str(), family);
    assert_eq!(
        reference_storage::naming::pdf_name(rule, &rows[0], "x.pdf"),
        Some(format!("{family}2024.pdf"))
    );
    work.title = family.repeat(40);
    let title_key = key_stem("{title}", &work).ok_or("missing key")?;
    assert!(title_key.bytes().all(|b| b.is_ascii_alphanumeric()));
    assert_ne!(title_key, stem);
    Ok(())
}

#[test]
fn imported_japanese_authors_share_the_registration_rule_and_reserve_keys() -> TestResult {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("records.ris");
    let _store = SqliteStore::open(&db)?;
    let record = "AU  - \u{5c71}\u{7530}, A\nPY  - 2024\nER  -\n";
    fs::write(
        &file,
        format!("TY  - JOUR\nTI  - One\n{record}TY  - JOUR\nTI  - Two\n{record}"),
    )?;
    let plan = transfer::preview_named(
        &db,
        &file,
        Format::Ris,
        "source",
        None,
        "{author}{year}",
        "{original}",
    )?;
    assert_eq!(plan.rows[0].key, "ref2024x66d8055c0b");
    assert_eq!(plan.rows[1].key, "ref2024x66d8055c0bn2");
    Ok(())
}

#[test]
fn generated_stems_and_duplicate_suffixes_remain_portable() -> TestResult {
    let dir = tempfile::tempdir()?;
    let mut library = Library::new(SqliteStore::open(dir.path().join("db"))?);
    let mut work = fixtures()?[0].bibliography();
    for (name, template) in [
        ("U.S. Department of Health", "{author}{year}"),
        ("Group", "fig-{author}{year}"),
        ("fig", "{author}"),
        ("Group", "{author}--{year}"),
    ] {
        work.authors = vec![Author::Organization(name.into())];
        let stem = key_stem(template, &work).ok_or("missing stem")?;
        for index in 0..2 {
            let id = register(&mut library, "", &work, template)?;
            let key = library
                .list()?
                .into_iter()
                .find(|work| work.id == id)
                .ok_or("missing work")?
                .citation_key;
            if index == 0 {
                assert_eq!(key.as_str(), stem);
            }
            assert!(!key.as_str().contains(".-") && !key.as_str().contains("--"));
            assert!(!key.as_str().starts_with("fig-"));
        }
    }
    Ok(())
}
