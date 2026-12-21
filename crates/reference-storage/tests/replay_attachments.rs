use std::{collections::BTreeSet, fs, sync::atomic::AtomicBool};

use reference_import::Format;
use reference_storage::{
    SqliteStore,
    transfer::{self, Action, Status},
};

#[test]
fn same_relative_pdf_path_after_consolidation_does_not_prove_matching_contents()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library.sqlite3");
    let mut store = SqliteStore::open(&db)?;
    let cancel = AtomicBool::new(false);
    let xml = dir.path().join("input.xml");
    let preview =
        |source: &str, root| transfer::preview(&db, &xml, Format::EndNoteXml, source, root);
    let record = |title| {
        format!(
            r#"<xml><records><record>
        <rec-number>1</rec-number><ref-type name="Journal Article"/>
        <titles><title>{title}</title></titles>
        <electronic-resource-num>10.1000/shared</electronic-resource-num>
        <urls><pdf-urls><url>internal-pdf://1/a.pdf</url></pdf-urls></urls>
        </record></records></xml>"#
        )
    };
    let a = dir.path().join("A");
    let b = dir.path().join("B");
    fs::create_dir_all(a.join("1"))?;
    fs::create_dir_all(b.join("1"))?;
    let first = b"%PDF-1.7 file from library A";
    let second = b"%PDF-1.7 file from library B";
    fs::write(a.join("1/a.pdf"), first)?;
    fs::write(b.join("1/a.pdf"), second)?;
    fs::write(&xml, record("Study"))?;
    let initial = transfer::apply(
        &db,
        &preview("A", None)?,
        &[Action::Insert],
        &cancel,
        |_| {},
    )?;
    assert_eq!((initial.attached, initial.missing), (0, 1));
    fs::write(&xml, record("Study revision"))?;
    transfer::apply(
        &db,
        &preview("B", Some(&b))?,
        &[Action::Separate],
        &cancel,
        |_| {},
    )?;
    let pair = store
        .duplicate_scan()?
        .next_pair(&mut store, &BTreeSet::new())?
        .ok_or("pair")?;
    let keep = pair.works()[0].id;
    store.merge_duplicate(&pair, keep)?;
    let original = store.attachments(keep)?;
    let managed = &original.first().ok_or("managed copy")?.path;
    fs::write(&xml, record("Study"))?;
    let replay = || -> Result<_, Box<dyn std::error::Error>> {
        let plan = preview("A", Some(&a))?;
        assert_eq!(plan.rows[0].status, Status::Existing);
        let result = transfer::apply(&db, &plan, &[Action::Keep], &cancel, |_| {})?;
        assert_eq!((result.matched, result.failed), (1, 0));
        Ok((result.attached, result.missing))
    };
    assert_eq!(replay()?, (0, 1));
    assert_eq!(fs::read(a.join("1/a.pdf"))?, first);
    assert_eq!(fs::read(b.join("1/a.pdf"))?, second);
    assert_eq!(fs::read(managed)?, second);
    assert_eq!(store.attachments(keep)?, original);
    fs::write(a.join("1/a.pdf"), second)?;
    assert_eq!(replay()?, (1, 0));
    fs::write(managed, first)?;
    assert_eq!(replay()?, (0, 1));
    assert_eq!(fs::read(managed)?, first);
    fs::remove_file(managed)?;
    fs::write(a.join("1/a.pdf"), first)?;
    assert_eq!(replay()?, (0, 1));
    assert!(store.attachments(keep)?[0].missing);
    fs::write(a.join("1/a.pdf"), second)?;
    assert_eq!(replay()?, (1, 0));
    let recovered = store.attachments(keep)?;
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].id, original[0].id);
    assert_eq!(fs::read(&recovered[0].path)?, second);
    Ok(())
}
