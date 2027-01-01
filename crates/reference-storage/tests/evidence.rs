//! The text index is replaceable. A confirmed citation is user data.
mod support;
use reference_application::Library;
use reference_domain::{
    research::{ProjectSpec, ReportId},
    worksheet::{Cell, Evidence, FieldKind, FieldSpec, Observation},
};
use reference_storage::{
    AttachmentMode as Mode, AttachmentRole as Role, PdfState as State, SqliteStore,
};
use std::fs;
use support::{TestResult, fixtures};

#[test]
fn at03_quoted_value_is_atomic_project_local_and_survives_index_replacement() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let file = dir.path().join("source.pdf");
    fs::write(&file, b"%PDF-1.5\nbody\n%%EOF")?;
    let mut lib = Library::new(SqliteStore::open(&path)?);
    for work in fixtures()? {
        lib.register(&work.id, &work.bibliography())?;
    }
    let ids: Vec<_> = lib
        .list()?
        .into_iter()
        .filter_map(|row| ReportId::of(&row.citation_key))
        .collect();
    let mut start = |name| {
        lib.start_research_project(
            ProjectSpec::new(name, "Study")
                .ok_or(reference_application::ResearchError::InvalidValue)?,
            &ids,
            &[FieldSpec::new("Participants", FieldKind::Number)],
            &[],
        )
    };
    let trial = start("Study")?;
    let other = start("Other")?;
    let field = &lib.research_fields(trial.id)?[0];
    let rows = lib.research_rows(trial.id, None, 10)?;
    let member = &rows[0].latest;
    let mut db = SqliteStore::open(&path)?;
    let attachment = db.attach(rows[0].work, &file, Role::Main, Mode::External)?;
    let src = db.pdf_source(attachment.id)?;
    let raw = "Trial: 120 participants";
    db.index_pdf(
        &src,
        State::Ready,
        &[
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            raw.into(),
        ],
    )?;
    let selection = Evidence {
        attachment_id: attachment.id,
        sha256: src.sha256.clone().ok_or("digest")?,
        page: 5,
        printed_page: Some("S42".into()),
        range: Some(7..23),
        quote: "120 participants".into(),
        bounds: Some([0.2, 0.1, 0.8, 0.3]),
    };
    let n = Cell::Value("120".into());
    let mut invalid = selection.clone();
    invalid.range = Some(2..18);
    assert!(
        lib.save_research_evidence(member, field, &Default::default(), n.clone(), invalid)
            .is_err()
    );
    assert!(
        lib.save_research_evidence(
            &rows[1].latest,
            field,
            &Default::default(),
            n.clone(),
            selection.clone()
        )
        .is_err()
    );
    assert!(
        lib.save_research_evidence(
            member,
            field,
            &Default::default(),
            Cell::Value("bad".into()),
            selection.clone()
        )
        .is_err()
    );
    assert!(lib.research_cells(trial.id, &ids)?.is_empty());
    lib.save_research_evidence(
        member,
        field,
        &Default::default(),
        n.clone(),
        selection.clone(),
    )?;
    let manual = Evidence {
        page: 1,
        printed_page: None,
        range: None,
        quote: String::new(),
        bounds: None,
        ..selection.clone()
    };
    let mut stale = Library::new(SqliteStore::open_existing(&path)?);
    let before = stale.research_snapshot(trial.id)?;
    let observed = Observation::read(&before.cells, &before.revisions, member.report, field.id);
    assert_eq!(stale.research_evidence(member)?.len(), 1);
    lib.save_research_evidence(member, field, &observed, n.clone(), manual.clone())?;
    assert!(matches!(
        stale.save_research_evidence(member, field, &observed, n.clone(), manual.clone()),
        Err(reference_application::ResearchError::Conflict)
    ));
    let latest = lib.research_observation(member, field)?;
    assert_eq!(latest.value, observed.value);
    assert!(latest.revision > observed.revision);
    // Preparing and cancelling a replacement must preserve every quote.
    let pages = db.evidence_pages(member, field)?;
    assert_eq!(pages.len(), 2);
    assert_eq!(pages.iter().map(|(_, p)| *p).collect::<Vec<_>>(), [5, 1]);
    assert_eq!(lib.research_observation(member, field)?, latest);
    assert!(
        db.evidence_pages(member, &lib.research_fields(other.id)?[0])
            .is_err()
    );
    let after = lib.research_snapshot(trial.id)?;
    assert_eq!(before.cells, after.cells);
    assert_eq!(after.revisions[&(member.report, field.id)], latest.revision);
    for attempted in [Cell::Value("121".into()), Cell::Empty] {
        assert!(matches!(
            stale.set_research_cell(member, field, &observed, attempted),
            Err(reference_application::ResearchError::Conflict)
        ));
        assert_eq!(lib.research_evidence(member)?.len(), 2);
    }
    assert!(
        lib.research_evidence(&lib.research_rows(other.id, None, 10)?[0].latest)?
            .is_empty()
    );
    drop(lib);
    let mut lib = Library::new(SqliteStore::open(&path)?);
    let confirmed = lib.research_evidence(member)?;
    assert_eq!(confirmed.len(), 2);
    assert_eq!(confirmed[0].source, selection);
    assert_eq!(confirmed[0].field, field.id);
    assert_eq!(confirmed[1].source, manual);
    assert!(confirmed.iter().all(|e| !e.stale));
    // The full copy recovers a linked source even after the original
    // disappears. The automatic copy must bind to the same attachment ID.
    let full = dir.path().join("full");
    let auto = dir.path().join("auto");
    db.full_backup(&full, false, |_, _| {})?;
    db.automatic_backup(&auto)?;
    fs::rename(&file, dir.path().join("old.pdf"))?;
    let rescue = reference_storage::RestoreOptions {
        rescue: Some(full.clone()),
        ..Default::default()
    };
    for (snapshot, options, folder) in [
        (&full, Default::default(), "complete"),
        (&auto, rescue, "recovered"),
    ] {
        let restored = SqliteStore::restore_snapshot(snapshot, &dir.path().join(folder), &options)?;
        let copy = SqliteStore::open_existing(&restored.database)?;
        let hits = copy.search_pdf("120 participants", None, 5)?;
        assert_eq!(hits.len(), 1);
        assert_eq!(
            (hits[0].attachment_id, hits[0].page),
            (selection.attachment_id, 5)
        );
        let reopened = Library::new(copy);
        assert_eq!(reopened.research_evidence(member)?, confirmed);
        assert_eq!(reopened.research_observation(member, field)?, latest);
        assert_eq!(
            reopened.research_cells(trial.id, &ids)?[&(member.report, field.id)],
            n
        );
    }
    fs::rename(dir.path().join("old.pdf"), &file)?;
    db.index_pdf(&src, State::Ready, &["other extraction".into()])?;
    assert!(lib.research_evidence(member)?[0].stale);
    fs::write(&file, b"%PDF-1.5\nnext\n%%EOF")?;
    assert!(lib.research_evidence(member)?.iter().all(|e| e.stale));
    assert!(
        lib.save_research_evidence(member, field, &latest, Cell::Value("99".into()), manual)
            .is_err()
    );
    assert_eq!(
        lib.research_cells(trial.id, &ids)?[&(member.report, field.id)],
        n
    );
    db.remove_attachment(&attachment)?;
    assert_eq!(lib.research_evidence(member)?[0].source, selection);
    lib.set_research_cell(member, field, &latest, Cell::Value("121".into()))?;
    assert!(lib.research_evidence(member)?.is_empty());
    Ok(())
}

#[test]
fn manual_managed_source_is_idempotent_and_a_failed_evidence_insert_rolls_back_the_value()
-> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let file = dir.path().join("source.pdf");
    fs::write(&file, b"%PDF-1.5\nbody\n%%EOF")?;
    let mut lib = Library::new(SqliteStore::open(&path)?);
    let [item, _, _] = fixtures()?;
    lib.register(&item.id, &item.bibliography())?;
    let report = ReportId::of(&lib.list()?[0].citation_key).ok_or("report")?;
    let project = lib.start_research_project(
        ProjectSpec::new("Study", "Question").ok_or("spec")?,
        &[report],
        &[FieldSpec::new("Notes", FieldKind::Text)],
        &[],
    )?;
    let row = &lib.research_rows(project.id, None, 1)?[0];
    let member = &row.latest;
    let field = &lib.research_fields(project.id)?[0];
    let mut db = SqliteStore::open(&path)?;
    let attachment = db.attach(row.work, &file, Role::Main, Mode::Managed)?;
    let note = Evidence {
        attachment_id: attachment.id,
        sha256: attachment.sha256.ok_or("digest")?,
        page: 2,
        printed_page: Some("iv".into()),
        range: None,
        quote: String::new(),
        bounds: None,
    };
    let n = Cell::Value("notes".into());
    lib.save_research_evidence(member, field, &Default::default(), n.clone(), note.clone())?;
    let latest = lib.research_observation(member, field)?;
    lib.save_research_evidence(member, field, &latest, n.clone(), note.clone())?;
    assert_eq!(lib.research_observation(member, field)?, latest);
    assert_eq!(lib.research_evidence(member)?.len(), 1);
    let conn = rusqlite::Connection::open(&path)?;
    conn.execute_batch("CREATE TRIGGER reject_source BEFORE INSERT ON research_evidence BEGIN SELECT RAISE(ABORT,'reject'); END;")?;
    assert!(
        lib.save_research_evidence(
            member,
            field,
            &latest,
            Cell::Value("edited".into()),
            note.clone()
        )
        .is_err()
    );
    conn.execute_batch("DROP TRIGGER reject_source")?;
    assert_eq!(
        lib.research_cells(project.id, &[report])?[&(report, field.id)],
        n
    );
    assert_eq!(lib.research_evidence(member)?[0].source, note);
    assert_eq!(lib.research_observation(member, field)?, latest);
    fs::write(&attachment.path, b"%PDF-1.5\nnext\n%%EOF")?;
    assert!(lib.research_evidence(member)?[0].stale);
    lib.set_research_cell(member, field, &latest, Cell::Empty)?;
    assert!(lib.research_evidence(member)?.is_empty());
    Ok(())
}

#[test]
fn clearing_and_recreating_the_same_value_cannot_revive_an_old_edit() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("live");
    let mut writer = Library::new(SqliteStore::open(&path)?);
    let [item, _, _] = fixtures()?;
    writer.register(&item.id, &item.bibliography())?;
    let report = ReportId::of(&writer.list()?[0].citation_key).ok_or("report")?;
    let project = writer.start_research_project(
        ProjectSpec::new("Study", "").ok_or("spec")?,
        &[report],
        &[FieldSpec::new("N", FieldKind::Number)],
        &[],
    )?;
    let member = &writer.research_rows(project.id, None, 1)?[0].latest;
    let field = &writer.research_fields(project.id)?[0];
    let mut other = Library::new(SqliteStore::open_existing(&path)?);
    let value = Cell::Value("120".into());
    let initial = other.research_observation(member, field)?;
    writer.set_research_cell(member, field, &initial, value.clone())?;
    let saved = other.research_observation(member, field)?;
    writer.set_research_cell(member, field, &saved, Cell::Empty)?;
    let cleared = writer.research_observation(member, field)?;
    assert_eq!(cleared.value, Cell::Empty);
    assert!(cleared.revision > saved.revision);
    let snapshot = other.research_snapshot(project.id)?;
    assert!(snapshot.cells.is_empty());
    assert_eq!(snapshot.revisions[&(report, field.id)], cleared.revision);
    assert!(matches!(
        other.set_research_cell(member, field, &initial, value.clone()),
        Err(reference_application::ResearchError::Conflict)
    ));
    writer.set_research_cell(member, field, &cleared, value.clone())?;
    let recreated = writer.research_observation(member, field)?;
    assert_eq!(saved.value, recreated.value);
    assert!(recreated.revision > cleared.revision);
    assert!(matches!(
        other.set_research_cell(member, field, &saved, Cell::Empty),
        Err(reference_application::ResearchError::Conflict)
    ));
    writer.set_research_cell(member, field, &recreated, Cell::Missing)?;
    let missing = writer.research_observation(member, field)?;
    writer.set_research_cell(member, field, &missing, value.clone())?;
    assert!(matches!(
        other.set_research_cell(member, field, &recreated, Cell::Empty),
        Err(reference_application::ResearchError::Conflict)
    ));
    assert_eq!(
        writer.research_cells(project.id, &[report])?[&(report, field.id)],
        value
    );
    Ok(())
}
