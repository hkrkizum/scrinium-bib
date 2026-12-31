//! Separate evaluations and repeated measures must stay with their report.
mod support;

use reference_application::{AppraisalStore, Library};
use reference_domain::{
    appraisal::Appraisal,
    research::{ProjectSpec, ReportId},
    worksheet::{Cell, Evidence, FieldKind, FieldSpec},
};
use reference_storage::{AttachmentMode, AttachmentRole, SqliteStore};
use support::{TestResult, fixtures};

fn measure(time: &str) -> Appraisal {
    Appraisal::Measurement {
        group: "Intervention".into(),
        time: time.into(),
        outcome: "Speed".into(),
        value: "0".into(),
        unit: "m/s".into(),
    }
}

fn risk(reason: &str) -> Appraisal {
    Appraisal::Risk {
        method: "Study team rubric".into(),
        version: "1".into(),
        target: "Speed".into(),
        domain: "Missing data".into(),
        judgement: "Low".into(),
        reason: reason.into(),
    }
}

#[test]
fn repeated_outcomes_and_risk_domains_survive_restart_and_reject_stale_edits() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let mut lib = Library::new(SqliteStore::open(&path)?);
    for work in fixtures()? {
        lib.register(&work.id, &work.bibliography())?;
    }
    let ids: Vec<_> = lib
        .list()?
        .into_iter()
        .filter_map(|r| ReportId::of(&r.citation_key))
        .collect();
    let a = lib.start_research_project(ProjectSpec::new("A", "").ok_or("spec")?, &ids, &[], &[])?;
    let b = lib.start_research_project(ProjectSpec::new("B", "").ok_or("spec")?, &ids, &[], &[])?;
    let rows = lib.research_rows(a.id, None, 2)?;
    let member = &rows[0].latest;
    let other = &lib.research_rows(b.id, None, 2)?[0].latest;
    let mut db = SqliteStore::open_existing(&path)?;
    for invalid in [risk("  "), measure(""), measure("1\0")] {
        assert!(db.save_appraisal(member, None, &invalid, None).is_err());
    }
    for value in [measure("Week 0"), measure("Week 1"), risk("Complete data")] {
        db.save_appraisal(member, None, &value, None)?;
    }
    drop(db);
    let mut db = SqliteStore::open_existing(&path)?;
    let entries = db.appraisals(member)?;
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0].value, measure("Week 0"));
    assert_eq!(entries[1].value, measure("Week 1"));
    assert_eq!(entries[2].value, risk("Complete data"));
    assert!(db.appraisals(other)?.is_empty());
    assert!(db.delete_appraisal(other, &entries[0]).is_err());
    assert!(db.delete_appraisal(&rows[1].latest, &entries[0]).is_err());
    let changed = measure("Week 4");
    db.save_appraisal(member, Some(&entries[1]), &changed, None)?;
    assert!(
        db.save_appraisal(member, Some(&entries[1]), &measure("Week 5"), None)
            .is_err()
    );
    assert!(db.delete_appraisal(member, &entries[1]).is_err());
    db.delete_appraisal(member, &entries[0])?;
    let updated = db.appraisals(member)?;
    assert_eq!(updated.len(), 2);
    assert_eq!(updated[0].value, changed);
    lib.remove_report(member)?;
    assert!(
        db.save_appraisal(member, None, &measure("Week 5"), None)
            .is_err()
    );
    assert!(db.appraisals(member).is_err());
    lib.add_reports(a.id, &ids)?;
    assert!(db.delete_appraisal(member, &updated[0]).is_err());
    let rejoined = &lib.research_rows(a.id, None, 1)?[0].latest;
    assert_eq!(db.appraisals(rejoined)?, updated);
    Ok(())
}

#[test]
fn preserve_confirmed_sources_separately_from_later_cell_changes() -> TestResult {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("library");
    let file = dir.path().join("file.pdf");
    std::fs::write(&file, b"%PDF-1.4\nsource\n%%EOF")?;
    let mut lib = Library::new(SqliteStore::open(&path)?);
    for work in fixtures()? {
        lib.register(&work.id, &work.bibliography())?;
    }
    let ids: Vec<_> = lib
        .list()?
        .into_iter()
        .filter_map(|r| ReportId::of(&r.citation_key))
        .collect();
    let p = lib.start_research_project(
        ProjectSpec::new("A", "").ok_or("spec")?,
        &ids,
        &[FieldSpec::new("Notes", FieldKind::Text)],
        &[],
    )?;
    let other =
        lib.start_research_project(ProjectSpec::new("B", "").ok_or("spec")?, &ids, &[], &[])?;
    let field = &lib.research_fields(p.id)?[0];
    let rows = lib.research_rows(p.id, None, 2)?;
    let member = &rows[0].latest;
    let mut db = SqliteStore::open_existing(&path)?;
    let file_info = db.attach(
        rows[0].work,
        &file,
        AttachmentRole::Main,
        AttachmentMode::External,
    )?;
    let src = db.pdf_source(file_info.id)?;
    let evidence = Evidence {
        attachment_id: file_info.id,
        sha256: src.sha256.ok_or("source")?,
        page: 3,
        printed_page: Some("S2".into()),
        range: Some(0..4),
        quote: "Data".into(),
        bounds: None,
    };
    let raw = Cell::Value("Trial data".into());
    lib.save_research_evidence(member, field, &Default::default(), raw.clone(), evidence)?;
    let link = &lib.research_evidence(member)?[0];
    let value = risk("Complete follow-up");
    let foreign = &lib.research_rows(other.id, None, 2)?[0].latest;
    for event in [&rows[1].latest, foreign] {
        assert!(db.save_appraisal(event, None, &value, Some(link)).is_err());
    }
    db.save_appraisal(member, None, &value, Some(link))?;
    lib.set_research_cell(
        member,
        field,
        &lib.research_observation(member, field)?,
        Cell::Empty,
    )?;
    assert!(lib.research_evidence(member)?.is_empty());
    let entry = &db.appraisals(member)?[0];
    assert_eq!(entry.source.as_ref(), Some(link));
    assert!(db.save_appraisal(member, None, &value, Some(link)).is_err());
    db.save_appraisal(member, Some(entry), &risk("Verified"), Some(link))?;
    assert_eq!(db.appraisals(member)?[0].source.as_ref(), Some(link));
    std::fs::write(&file, b"%PDF-1.4\nnew-v1\n%%EOF")?;
    let stale = &db.appraisals(member)?[0];
    assert!(
        stale
            .source
            .as_ref()
            .is_some_and(|s| s.stale && s.source.quote == "Data")
    );
    db.save_appraisal(member, Some(stale), &value, None)?;
    assert!(db.appraisals(member)?[0].source.is_none());
    Ok(())
}
