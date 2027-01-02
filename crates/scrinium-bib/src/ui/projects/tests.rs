use super::*;

#[test]
fn a_passive_reload_preserves_submission_inputs_only_for_the_reviewed_revision()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("projects.sqlite3");
    crate::ui::document_samples::seed(&db)?;
    let catalog = store::create(
        &db,
        "Paper",
        &dir.path().join("paper.json"),
        Format::CslJson,
    )?;
    let before = catalog.active().ok_or("missing project")?.clone();
    let review = store::preview(&db, &before, store::Change::Add(vec![ReferenceId(1)]))?;
    let submission = Submission {
        chapters: vec![dir.path().join("chapter.qmd")],
        filename: "submission.zip".into(),
        ..Default::default()
    };
    let mut writing = Writing {
        catalog,
        showing: Some(before.name.clone()),
        review: Some((review, Some(submission))),
        stale: vec!["old-key".into()],
        message: Some("project-key"),
        reload_due: true,
        ..Default::default()
    };
    assert!(writing.take_reload());
    let other = store::create(
        &db,
        "Other",
        &dir.path().join("other.json"),
        Format::CslJson,
    )?;
    writing.reloaded(other);
    let (review, inputs) = writing.review.as_ref().ok_or("lost review")?;
    let inputs = inputs.as_ref().ok_or("lost submission")?;
    assert_eq!(review.before(), &before);
    assert_eq!(writing.stale, ["old-key"]);
    assert_eq!(writing.message, Some("project-key"));
    assert_eq!(inputs.filename, "submission.zip");
    assert_eq!(inputs.chapters, [dir.path().join("chapter.qmd")]);
    let revised = store::configure(&db, &before, store::Setting::Auto(true))?;
    writing.reloaded(revised);
    assert!(writing.review.is_none());
    assert!(writing.stale.is_empty());
    assert!(writing.message.is_none());
    Ok(())
}

#[test]
fn a_project_reload_requested_during_publication_runs_once_when_idle() {
    let mut writing = Writing {
        pending: 2,
        reload_due: true,
        ..Default::default()
    };
    assert!(!writing.take_reload());
    writing.pending = 0;
    writing.changing = true;
    assert!(!writing.take_reload());
    writing.changing = false;
    assert!(writing.take_reload());
    assert!(!writing.take_reload());
}

#[test]
fn refresh_receipts_only_clear_the_checked_project() -> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("projects.sqlite3");
    crate::ui::document_samples::seed(&db)?;
    let path = dir.path().join("refs.json");
    let catalog = store::create(&db, "Paper", &path, Format::CslJson)?;
    let mut writing = Writing {
        catalog,
        waiting: vec!["Other".into()],
        ..Default::default()
    };
    let path = path.canonicalize()?;
    assert!(!writing.project_checked(&dir.path().join("ordinary.json"), true));
    assert!(writing.project_checked(&path, true));
    assert!(writing.project_checked(&path, true));
    assert_eq!(writing.waiting, ["Other", "Paper"]);
    assert!(writing.project_checked(&path, false));
    assert_eq!(writing.waiting, ["Other"]);
    Ok(())
}

#[test]
fn context_copy_follows_the_clicked_work_and_suppresses_late_results() {
    let mut copies = style_clipboard::Copies::default();
    let selected = [ReferenceId(3)];
    let clicked = [ReferenceId(7)];
    let request = ProjectCopy {
        publication: PublishRequest {
            session: Default::default(),
            db: PathBuf::from("library.sqlite3"),
            target: "Report".into(),
            ids: clicked.to_vec(),
            locator: None,
        },
        selection: selected.to_vec(),
        generation: 2,
        ticket: copies.start(),
    };
    assert_eq!(request.publication.ids, clicked);
    assert!(request.current(&copies, 2, &selected, Some("Report")));
    assert!(!request.current(&copies, 3, &selected, Some("Report")));
    assert!(!request.current(&copies, 2, &clicked, Some("Report")));
    assert!(!request.current(&copies, 2, &selected, Some("Other")));
    assert!(!request.current(&copies, 2, &selected, None));
    copies.invalidate();
    assert!(!request.current(&copies, 2, &selected, Some("Report")));
}

#[test]
fn marker_picker_explains_its_choices_and_invalid_delimiters() {
    for key in [
        "project-syntax-edit",
        "project-syntax-standard",
        "project-syntax-pandoc",
        "project-syntax-custom",
        "project-syntax-error",
        "project-syntax-note",
    ] {
        assert_ne!(label(key), key);
    }
}

#[test]
fn project_dialog_describes_both_manuscript_types() {
    for key in ["project-word-help", "project-word-path"] {
        let prompt = label(key).to_ascii_lowercase();
        assert!(prompt.contains("odt") && prompt.contains("docx"));
    }
    for key in [
        "project-word-mode",
        "project-word-open",
        "project-word-start",
    ] {
        assert_ne!(label(key), key);
        assert!(!label(key).contains("Word"));
    }
}

#[test]
fn repair_audit_keeps_position_counts_and_protects_cited_sources()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("paper.qmd");
    let target = dir.path().join("refs.json");
    std::fs::write(&file, "---\nbibliography: refs.json\n---\n[@A; @B] [@A]\n")?;
    let mut audit = repair::Audit::default();
    audit.quarto(
        std::slice::from_ref(&file),
        &["A".into(), "C".into()],
        &target,
    )?;
    assert_eq!(audit.positions, 2);
    assert_eq!(audit.sites["A"].len(), 2);
    assert!(audit.missing.contains("B"));
    assert!(!audit.can_remove("A"));
    assert!(audit.can_remove("C"));
    assert!(audit.inputs_current());
    std::fs::write(&file, "---\nbibliography: other.json\n---\n[@B]")?;
    assert!(!audit.inputs_current());
    Ok(())
}

#[test]
fn audit_blocks_partly_repaired_quarto_sources_and_keeps_confirmed_choices() {
    let mut audit = repair::Audit::default();
    audit.missing.extend(["A".to_string(), "B".to_string()]);
    audit.choose("A", ReferenceId(1));
    assert_eq!(audit.unresolved(), 1);
    audit.choose("B", ReferenceId(2));
    assert_eq!(audit.unresolved(), 0);
}

#[test]
fn candidate_lookup_finds_title_and_doi_without_a_writable_connection()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::services::operations::fixtures::SqliteStore;
    use reference_application::Library;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("review.sqlite3");
    crate::ui::document_samples::seed(&db)?;
    let mut library = Library::new(SqliteStore::open_existing(&db)?);
    let mut sample = SqliteStore::read_selection(&db, &[ReferenceId(1)])?
        .remove(0)
        .bibliography;
    sample.title = "Audited work".into();
    sample.doi = Some("10.1010/repair".into());
    let id = library.register("PaperKey", &sample)?;
    for term in ["PaperKey", "Audited", "10.1010/repair"] {
        assert_eq!(repair::search(&db, term)?[0], id);
    }
    Ok(())
}

#[test]
fn candidate_lookup_keeps_all_matches_when_one_condition_exceeds_fifty()
-> Result<(), Box<dyn std::error::Error>> {
    use crate::services::operations::fixtures::SqliteStore;
    use reference_application::Library;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("review.sqlite3");
    crate::ui::document_samples::seed(&db)?;
    let mut library = Library::new(SqliteStore::open_existing(&db)?);
    let mut sample = SqliteStore::read_selection(&db, &[ReferenceId(1)])?
        .remove(0)
        .bibliography;
    sample.title = "Cohort Paper".into();
    for n in 1..=51 {
        let key = if n == 1 {
            "Cohort".to_owned()
        } else {
            format!("Candidate{n}")
        };
        library.register(&key, &sample)?;
        if n >= 49 {
            let ids = repair::search(&db, "Cohort")?;
            assert_eq!(ids.len(), n);
            assert_eq!(repair::candidates(&db, &ids, 0)?.len(), n.min(50));
            if n == 51 {
                assert_eq!(repair::candidates(&db, &ids, 1)?[0].id, ids[50]);
            } else {
                assert!(repair::candidates(&db, &ids, 1).is_err());
            }
        }
    }
    Ok(())
}

#[test]
fn repair_recheck_distinguishes_selected_sources_and_registration_only()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("paper.qmd");
    let db = dir.path().join("library.sqlite3");
    crate::ui::document_samples::seed(&db)?;
    let catalog = store::create(&db, "Paper", &dir.path().join("refs.json"), Format::CslJson)?;
    let project = catalog.active().ok_or("missing project")?;
    std::fs::write(&file, "---\nbibliography: refs.json\n---\n[@missing]")?;
    assert_eq!(repair::recheck(&db, project, &[]), "repair36-registration");
    assert_eq!(
        repair::recheck(&db, project, std::slice::from_ref(&file)),
        "repair36-incomplete"
    );
    std::fs::write(&file, "---\nbibliography: refs.json\n---\nNo references")?;
    assert_eq!(repair::recheck(&db, project, &[file]), "repair36-checked");
    Ok(())
}

#[test]
fn submission_repair_blocks_unread_prose_even_with_the_right_bibliography()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("body.qmd");
    let target = dir.path().join("refs.json");
    std::fs::write(&file, "---\nbibliography: refs.json\n---\n<pre>[@a]")?;
    let mut audit = repair::Audit::default();
    audit.quarto(&[file], &["a".into()], &target)?;
    assert!(!audit.can_remove("a"));
    Ok(())
}

#[test]
fn labeled_project_options_have_translations() {
    for key in [
        "project-labels-on",
        "project-labels-off",
        "project-labels-setup",
        "project-labels-error",
    ] {
        assert_ne!(label(key), key);
    }
}
