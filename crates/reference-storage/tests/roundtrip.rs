//! AT-01 and AT-08 use only the synthetic A, B and C bibliography.
mod support;

use std::{fmt::Write, fs, sync::atomic::AtomicBool};

use reference_application::{
    ReferenceSearch, ReferenceStore, SearchFilter, SearchRequest, SearchSort,
};
use reference_domain::{Author, Reference};
use reference_import::Format;
use reference_storage::{
    Attachment, AttachmentMode, AttachmentRole, SqliteStore,
    transfer::{self, Action, Status},
};
use sha2::{Digest, Sha256};
use support::{TestResult, fixtures};

const AVAILABLE: [&str; 3] = ["A/main.pdf", "A/extra data.pdf", "B/main.pdf"];

fn xml() -> TestResult<String> {
    let mut text = String::from(r#"<?xml version="1.0" encoding="UTF-8"?><xml><records>"#);
    let files = [
        "<url>internal-pdf://A/main.pdf</url><url>internal-pdf://A/extra%20data.pdf</url>",
        "<url>internal-pdf://B/main.pdf</url>",
        "<url>internal-pdf://C/absent.pdf</url>",
    ];
    for (i, fixture) in fixtures()?.iter().enumerate() {
        let work = fixture.bibliography();
        let author = match &work.authors[0] {
            Author::Person { family, given } => format!("{family}, {given}"),
            Author::Organization(name) => format!("{name},"),
        };
        write!(
            text,
            r#"<record><rec-number>{}</rec-number><ref-type name="{}"/>
            <label>{}</label><contributors><authors><author>{author}</author></authors></contributors>
            <titles><title>{}</title><secondary-title>{}</secondary-title></titles>
            <dates><year>{}</year></dates><urls><pdf-urls>{}</pdf-urls></urls></record>"#,
            i + 1,
            work.kind.name_en(),
            fixture.id,
            work.title,
            work.container_title.unwrap_or_default(),
            work.year.ok_or("fixture year")?,
            files[i]
        )?;
    }
    text.push_str("</records></xml>");
    Ok(text)
}

// Three distinct one-page documents, including two with the same basename.
fn pdf(marker: &str) -> TestResult<Vec<u8>> {
    let mut text = format!("%PDF-1.4\n% {marker}\n");
    let mut offsets = String::new();
    let objects = [
        "/Type /Catalog /Pages 2 0 R",
        "/Type /Pages /Kids [3 0 R] /Count 1",
        "/Type /Page /Parent 2 0 R /MediaBox [0 0 200 300] /Resources << >>",
    ];
    for (index, body) in objects.iter().enumerate() {
        writeln!(offsets, "{:010} 00000 n ", text.len())?;
        writeln!(text, "{} 0 obj\n<< {body} >>\nendobj", index + 1)?;
    }
    let xref = text.len();
    write!(
        text,
        "xref\n0 4\n0000000000 65535 f \n{offsets}trailer\n<< /Size 4 /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n"
    )?;
    Ok(text.into_bytes())
}

fn attachments(store: &SqliteStore, records: &[Reference]) -> TestResult<Vec<Attachment>> {
    let mut all = Vec::new();
    for record in records {
        all.extend(store.attachments(record.id)?);
    }
    assert_eq!(all.len(), 4);
    assert_eq!(all[0].work_id, records[0].id);
    assert_eq!(all[1].work_id, records[0].id);
    assert_eq!(all[2].work_id, records[1].id);
    assert_eq!(all[3].work_id, records[2].id);
    assert!(all[3].missing && all[3].sha256.is_none());
    for (i, (item, source)) in all.iter().zip(AVAILABLE).enumerate() {
        assert_eq!(item.mode, AttachmentMode::Managed);
        assert_eq!(
            item.role,
            if i == 1 {
                AttachmentRole::Supplement
            } else {
                AttachmentRole::Main
            }
        );
        assert!(!item.missing);
        let bytes = fs::read(&item.path)?;
        assert_eq!(bytes, pdf(source)?);
        let hash: String = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        assert_eq!(item.sha256.as_ref(), Some(&hash));
    }
    Ok(all)
}

fn check_search(store: &mut SqliteStore, records: &[Reference]) -> TestResult {
    for (term, expected) in [
        ("\u{3046}\u{3064}", 0),
        ("\u{03ba}", 1),
        ("PHQ-9", 1),
        ("HAM-D", 1),
    ] {
        let page = store.search(SearchRequest {
            filter: SearchFilter::TitleContains(term),
            sort: SearchSort::Registration,
            offset: 0,
            limit: 10,
            generation: 1,
        })?;
        assert_eq!(page.total, 1);
        assert_eq!(page.records, records[expected..=expected]);
    }
    Ok(())
}

#[test]
fn endnote_retry_and_independent_restore_keep_works_files_and_search_results() -> TestResult {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path().join("original");
    let source = root.join("PDF");
    for folder in ["A", "B", "C"] {
        fs::create_dir_all(source.join(folder))?;
    }
    for name in AVAILABLE {
        fs::write(source.join(name), pdf(name)?)?;
    }
    let file = root.join("records.xml");
    fs::write(&file, xml()?)?;
    let db = root.join("data.sqlite");
    let mut store = SqliteStore::open(&db)?;
    let preview = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(Format::EndNoteXml),
            "synthetic",
            Some(&source),
        )
    };
    let before = fs::read(&db)?;
    let first = preview()?;
    assert_eq!(fs::read(&db)?, before);
    assert!(store.list()?.is_empty());
    assert_eq!(first.rows.len(), 3);
    assert!(first.rows.iter().all(|row| row.status == Status::New));
    assert_eq!(
        first.rows.iter().map(|r| r.missing).collect::<Vec<_>>(),
        [0, 0, 1]
    );
    let cancel = AtomicBool::new(false);
    let imported = transfer::apply(&db, &first, &[Action::Insert; 3], &cancel, |_| {})?;
    assert_eq!(
        (imported.added, imported.attached, imported.missing),
        (3, 3, 1)
    );
    let records = store.list()?;
    assert_eq!(records.len(), 3);
    for ((record, row), fixture) in records.iter().zip(&first.rows).zip(fixtures()?) {
        assert_eq!(record.citation_key.as_str(), row.key);
        let mut work = record.bibliography.clone();
        assert!(
            work.metadata
                .iter()
                .any(|f| f.name == "label" && f.value == fixture.id)
        );
        work.metadata.clear();
        assert_eq!(work, fixture.bibliography());
    }
    let files = attachments(&store, &records)?;
    check_search(&mut store, &records)?;
    drop(store);

    let retry = preview()?;
    assert!(retry.rows.iter().all(|row| row.status == Status::Existing));
    let repeated = transfer::apply(&db, &retry, &[Action::Keep; 3], &cancel, |_| {})?;
    assert_eq!(
        (
            repeated.added,
            repeated.matched,
            repeated.updated,
            repeated.missing
        ),
        (0, 3, 0, 1)
    );
    let mut store = SqliteStore::open(&db)?;
    assert_eq!(store.list()?, records);
    // The summary counts available files. Compare identities and actual copies
    // separately to detect duplicate associations and leaked managed files.
    assert_eq!(attachments(&store, &records)?, files);
    assert_eq!(fs::read_dir(root.join("data.sqlite.files"))?.count(), 3);
    assert_eq!(fs::read_to_string(&file)?, xml()?);
    for name in AVAILABLE {
        assert_eq!(fs::read(source.join(name))?, pdf(name)?);
    }
    let backup = tmp.path().join("backup");
    let report = store.backup_to(&backup)?;
    assert_eq!((report.works, report.managed, report.missing), (3, 3, 1));
    drop(store);
    fs::rename(&root, tmp.path().join("offline"))?;

    let destination = tmp.path().join("restored");
    let restored = SqliteStore::restore_from(&backup, &destination)?;
    assert_eq!(
        (restored.works, restored.managed, restored.missing),
        (3, 3, 1)
    );
    assert_eq!(transfer::history(&restored.database)?, [repeated, imported]);
    let mut reopened = SqliteStore::open(&restored.database)?;
    assert_eq!(reopened.list()?, records);
    for (record, row) in records.iter().zip(first.rows) {
        assert_eq!(
            transfer::original(&restored.database, record.id)?,
            Some(row.record.raw)
        );
    }
    check_search(&mut reopened, &records)?;
    for (restored, original) in attachments(&reopened, &records)?.iter().zip(files) {
        assert_eq!(restored.id, original.id);
        assert_eq!(restored.sha256, original.sha256);
        if !restored.missing {
            assert!(restored.path.starts_with(&destination));
        }
    }
    Ok(())
}

// Each non-XML format gets a fresh library, with no PDF assumptions.
fn import_twice(format: Format, text: &str) -> TestResult<Vec<Reference>> {
    let tmp = tempfile::tempdir()?;
    let db = tmp.path().join("library.sqlite");
    drop(SqliteStore::open(&db)?);
    let file = tmp.path().join("records");
    fs::write(&file, text)?;
    let preview = || {
        transfer::preview(
            &db,
            &file,
            reference_import::parser(format),
            "synthetic",
            None,
        )
    };
    let first = preview()?;
    assert_eq!(first.rows.len(), 3);
    assert!(first.rows.iter().all(|r| r.status == Status::New));
    let cancel = AtomicBool::new(false);
    let imported = transfer::apply(&db, &first, &[Action::Insert; 3], &cancel, |_| {})?;
    assert_eq!((imported.total, imported.added), (3, 3));
    let records = SqliteStore::open(&db)?.list()?;
    assert_eq!(records.len(), 3);
    for ((record, row), fixture) in records.iter().zip(&first.rows).zip(fixtures()?) {
        assert_eq!(record.citation_key.as_str(), row.key);
        assert_eq!(record.bibliography, row.record.work);
        assert_eq!(record.bibliography.title, fixture.bibliography().title);
        assert_eq!(record.bibliography.year, fixture.bibliography().year);
    }
    let retry = preview()?;
    assert!(retry.rows.iter().all(|r| r.status == Status::Existing));
    let repeated = transfer::apply(&db, &retry, &[Action::Keep; 3], &cancel, |_| {})?;
    assert_eq!(
        (repeated.added, repeated.matched, repeated.updated),
        (0, 3, 0)
    );
    let mut store = SqliteStore::open(&db)?;
    assert_eq!(store.list()?, records);
    for (record, row) in records.iter().zip(first.rows) {
        assert_eq!(transfer::original(&db, record.id)?, Some(row.record.raw));
    }
    check_search(&mut store, &records)?;
    assert_eq!(fs::read_to_string(file)?, text);
    Ok(records)
}

#[test]
fn ris_without_ids_is_idempotent_for_same_author_same_year() -> TestResult {
    let mut text = String::new();
    for fixture in fixtures()? {
        let work = fixture.bibliography();
        let (kind, author) = match &work.authors[0] {
            Author::Person { family, given } => ("JOUR", format!("{family}, {given}")),
            Author::Organization(name) => ("RPRT", name.clone()),
        };
        writeln!(
            text,
            "TY  - {kind}\nTI  - {}\nAU  - {author}\nPY  - {}\nER  -",
            work.title,
            work.year.ok_or("fixture year")?
        )?;
    }
    let records = import_twice(Format::Ris, &text)?;
    assert_eq!(
        records[0].bibliography.authors,
        records[1].bibliography.authors
    );
    assert_ne!(records[0].citation_key, records[1].citation_key);
    assert_eq!(
        records[2].bibliography.kind,
        fixtures()?[2].bibliography().kind
    );
    Ok(())
}

#[test]
fn nbib_preserves_author_links_and_identifiers_on_retry() -> TestResult {
    let mut text = String::new();
    for (i, fixture) in fixtures()?.iter().enumerate() {
        let work = fixture.bibliography();
        let author = match &work.authors[0] {
            Author::Person { family, given } => format!("FAU - {family}, {given}"),
            Author::Organization(name) => format!("CN  - {name}"),
        };
        writeln!(
            text,
            "PMID- 0000000{i}\nTI  - {}\n{author}\nAD  - Test lab {i}\nDP  - {}\n",
            work.title,
            work.year.ok_or("fixture year")?
        )?;
    }
    let records = import_twice(Format::Nbib, &text)?;
    for (i, record) in records.iter().enumerate() {
        let work = &record.bibliography;
        assert_eq!(work.authors, fixtures()?[i].bibliography().authors);
        assert_eq!(work.pmid, Some(format!("0000000{i}")));
        assert!(work.metadata.iter().any(|field| field.name == "affiliation"
            && field.author == Some(0)
            && field.value == format!("Test lab {i}")));
    }
    Ok(())
}

#[test]
fn bibtex_keeps_the_original_citation_keys_and_group_author_on_retry() -> TestResult {
    let mut text = String::new();
    for fixture in fixtures()? {
        let work = fixture.bibliography();
        let (kind, author) = match &work.authors[0] {
            Author::Person { family, given } => ("article", format!("{family}, {given}")),
            Author::Organization(name) => ("techreport", format!("{{{name}}}")),
        };
        writeln!(
            text,
            "@{kind}{{{}, title={{{}}}, author={{{author}}}, year={}}}",
            fixture.id,
            work.title,
            work.year.ok_or("fixture year")?
        )?;
    }
    let records = import_twice(Format::BibTex, &text)?;
    for (record, fixture) in records.iter().zip(fixtures()?) {
        assert_eq!(record.citation_key.as_str(), fixture.id);
        assert_eq!(record.bibliography.authors, fixture.bibliography().authors);
        assert_eq!(record.bibliography.kind, fixture.bibliography().kind);
    }
    Ok(())
}
