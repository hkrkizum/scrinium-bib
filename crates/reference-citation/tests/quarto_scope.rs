//! Coverage and source-order semantics when scanning selected Quarto inputs.
use reference_citation::quarto::scan::check;
use std::{fs, io};

#[test]
fn scan_preserves_abstract_locations_and_distinguishes_forced_items() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("draft.qmd");
    fs::write(
        &file,
        concat!(
            "---\n",
            "title: 'Example [@title]'\n",
            "author: 'name@example.org'\n",
            "abstract: |\n",
            "  [@intro] in the abstract.\n",
            "  Results [@again; -@detail] and `@literal`.\n",
            "\n",
            "      [@example_code]\n",
            "\n",
            "  [@conclusion]\n",
            "nocite: ['@listed'] # @comment\n",
            "---\n",
            "[@again]\n"
        ),
    )?;
    let report = check(&[file], &["intro".into(), "uncited".into()]);
    assert!(report.complete());
    assert_eq!(
        report
            .occurrences
            .iter()
            .map(|hit| (hit.key.as_str(), hit.line, hit.nocite))
            .collect::<Vec<_>>(),
        [
            ("title", 2, false),
            ("intro", 5, false),
            ("again", 6, false),
            ("detail", 6, false),
            ("conclusion", 10, false),
            ("listed", 11, true),
            ("again", 13, false),
        ]
    );
    assert_eq!(report.uncited, ["uncited"]);
    Ok(())
}

#[test]
fn scan_requires_explicit_chapters_and_inherited_settings_without_reading_them() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let root = tmp.path();
    let folder = root.join("book");
    fs::create_dir(&folder)?;
    let project = root.join("_quarto.yml");
    let metadata = folder.join("_metadata.yaml");
    let inherited = root.join("common.yml");
    let intro = folder.join("intro.qmd");
    let last = folder.join("last.qmd");
    fs::write(&intro, "[@first]")?;
    fs::write(&last, "[@last]")?;
    fs::write(&metadata, "nocite: '@local'\n")?;
    fs::write(&inherited, "nocite: '@common'\n")?;
    fs::write(
        &project,
        "metadata-files: [common.yml]\nbook:\n  chapters:\n    - book/intro.qmd\n    - book/last.qmd\n  title: Example\n",
    )?;
    let keys = ["unused".into()];
    let mut files = vec![intro];
    let alone = check(&files, &keys);
    assert!(!alone.complete());
    assert!(alone.incomplete.contains(&metadata));
    assert!(alone.incomplete.contains(&project));
    assert!(alone.uncited.is_empty());
    assert_eq!(alone.missing, ["first"]);

    files.extend([project, metadata]);
    let partial = check(&files, &keys);
    assert!(!partial.complete());
    assert!(partial.incomplete.contains(&last));
    assert!(partial.incomplete.contains(&inherited));
    assert_eq!(partial.missing, ["first", "local"]);
    assert!(partial.uncited.is_empty());

    files.extend([last, inherited]);
    let full = check(&files, &keys);
    assert!(full.complete(), "{:?}", full.incomplete);
    assert_eq!(full.missing, ["first", "local", "last", "common"]);
    assert_eq!(full.uncited, ["unused"]);
    Ok(())
}

#[test]
fn scan_defers_absence_on_unsupported_selectors_and_ambiguous_metadata() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("draft.qmd");
    for settings in [
        "project:\n  render: ['*.qmd']",
        "format:\n  html:\n    nocite: '@*'",
        "metadata-files: https://example.org/remote.yaml",
        "abstract: '{{< include text.qmd >}}'",
        "extra: &forced '@not-expanded'\nnocite: *forced",
        "title: 'line one\n  [@not-expanded]'",
        "nocite: ['@ambiguous'",
        "book:\n  chapters: [draft.qmd, other.qmd]",
        "book: {chapters: [draft.qmd, other.qmd]}",
    ] {
        fs::write(&file, format!("---\n{settings}\n---\n[@known]\n"))?;
        let report = check(std::slice::from_ref(&file), &["absent".into()]);
        assert!(!report.complete(), "{settings}");
        assert!(report.uncited.is_empty(), "{settings}");
        assert_eq!(report.missing, ["known"], "{settings}");
    }
    Ok(())
}
