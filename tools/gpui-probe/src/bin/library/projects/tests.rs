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
        db: PathBuf::from("library.sqlite3"),
        target: "Report".into(),
        ids: clicked.to_vec(),
        selection: selected.to_vec(),
        generation: 2,
        locator: None,
        ticket: copies.start(),
    };
    assert_eq!(request.ids, clicked);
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
