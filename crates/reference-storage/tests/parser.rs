use reference_application::transfer::{Format, ImportedRecord, ParseError, Parser};
use reference_storage::{
    SqliteStore,
    transfer::{self, Action},
};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

#[test]
fn confirmation_reuses_the_injected_decoder_and_rejects_drift()
-> Result<(), Box<dyn std::error::Error>> {
    fn decoder(format: Format, _: &[u8]) -> Result<Vec<ImportedRecord>, ParseError> {
        static READS: AtomicUsize = AtomicUsize::new(0);
        assert_eq!(format, Format::Ris);
        let mut row = ImportedRecord::new("fixture", reference_domain::ReferenceKind::Report);
        row.work.title = format!("Version {}", READS.fetch_add(1, Ordering::Relaxed));
        Ok(vec![row])
    }
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("library");
    let file = dir.path().join("input");
    let _store = SqliteStore::open(&db)?;
    std::fs::write(&file, "fixture")?;
    let plan = transfer::preview(
        &db,
        &file,
        Parser::new(Format::Ris, decoder),
        "fixture",
        None,
    )?;
    assert!(
        transfer::apply(
            &db,
            &plan,
            &[Action::Insert],
            &AtomicBool::new(false),
            |_| {}
        )
        .is_err_and(|error| error.is_stale_import())
    );
    assert!(transfer::history(&db)?.is_empty());
    Ok(())
}
