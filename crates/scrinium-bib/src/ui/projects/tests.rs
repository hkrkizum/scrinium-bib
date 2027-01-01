use super::*;

#[test]
fn yaml_is_relative_to_the_manuscript_and_quotes_special_characters() {
    assert_eq!(
        yaml(Path::new("review/references.json")).as_deref(),
        Some("bibliography: references.json")
    );
    assert_eq!(
        yaml(Path::new("review/notes #1.bib")).as_deref(),
        Some(r#"bibliography: "notes #1.bib""#)
    );
    assert_eq!(yaml(Path::new("")), None);
}

#[test]
fn switching_dialects_preserves_the_chosen_basename() {
    let path = Path::new("project/refs.json");
    assert_eq!(
        suggest_path(path, Format::CslJson, Format::BibTex),
        Path::new("project/refs.bib")
    );
    let other = Path::new("custom.txt");
    assert_eq!(suggest_path(other, Format::BibTex, Format::CslJson), other);
}

#[test]
fn context_copy_follows_the_clicked_work_and_suppresses_late_results() {
    let mut copies = style_clipboard::Copies::default();
    let selected = [ReferenceId(3)];
    let clicked = [ReferenceId(7)];
    let request = ProjectCopy {
        publication: PublishRequest {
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
fn page_input_is_independent_of_marker_syntax_and_cannot_inject_an_extra_citation() {
    assert_eq!(page_locator(" 45 ").as_deref(), Some("p. 45"));
    assert_eq!(page_locator("45-47").as_deref(), Some("pp. 45-47"));
    for bad in ["", "4-", "45; @b", "3]", "-1", "2-1", "0", "1\n9"] {
        assert!(page_locator(bad).is_none());
    }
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
fn a_manuscript_or_yaml_config_is_not_a_bibliography_suggestion() {
    for name in [
        "paper.qmd",
        "draft.docx",
        "paper.ODT",
        "_quarto.yml",
        "book.yaml",
        "draft",
        "notes.txt",
    ] {
        assert!(yaml(Path::new(name)).is_none(), "{name}");
    }
    assert_eq!(
        yaml(Path::new("dir/refs.BIB")).as_deref(),
        Some("bibliography: refs.BIB")
    );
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
fn labeled_projects_copy_setup_for_the_sibling_filter() {
    let path = Path::new("paper/refs 1.json");
    assert_eq!(
        project_yaml(path, true).as_deref(),
        Some("bibliography: \"refs 1.json\"\nfilters: [scrinium.lua]")
    );
    assert_eq!(project_yaml(path, false), yaml(path));
    assert!(project_yaml(Path::new("manuscript.docx"), true).is_none());
    for key in [
        "project-labels-on",
        "project-labels-off",
        "project-labels-setup",
        "project-labels-error",
    ] {
        assert_ne!(label(key), key);
    }
}
