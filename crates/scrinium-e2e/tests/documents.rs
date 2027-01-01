use scrinium_e2e::{
    documents,
    environment::{Profile, Result},
};

#[test]
fn only_new_files_can_be_created_and_checks_are_read_only() -> Result {
    let profile = Profile::new()?;
    let path = profile.root().join("saved.docx");
    let name = path.display().to_string();
    let write = ["write-ooxml".to_owned(), name.clone()];
    let check = ["check-ooxml".to_owned(), name.clone()];
    assert!(documents::run(&check).is_err());
    documents::run(&write)?;
    let before = std::fs::read(&path)?;
    documents::run(&check)?;
    assert!(documents::run(&write).is_err());
    assert!(documents::run(&["check-legacy".into(), name]).is_err());
    assert_eq!(std::fs::read(path)?, before);
    Ok(())
}

#[test]
fn reject_empty_unknown_and_mixed_commands() {
    for args in [
        &[][..],
        &["unknown", "x"],
        &["quarto", "x", "--pandoc", "--q2"],
        &["quarto", "x", "--unknown"],
    ] {
        assert!(documents::run(&args.iter().map(|a| a.to_string()).collect::<Vec<_>>()).is_err());
    }
}
