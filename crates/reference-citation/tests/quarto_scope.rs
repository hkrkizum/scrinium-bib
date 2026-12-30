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

#[test]
fn integrity_counts_citation_sites_independently_from_keys_and_nocite() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let chapter = tmp.path().join("draft.qmd");
    fs::write(
        &chapter,
        "---\nnocite: '@E'\n---\n[@A; @B] [@A]\n@C [p. 7; see @D]\n[@D;\n-@B]\n",
    )?;
    let report = check(&[chapter], &[]);
    assert_eq!(report.positions, 4);
    assert_eq!(
        report
            .occurrences
            .iter()
            .map(|hit| (hit.key.as_str(), hit.position))
            .collect::<Vec<_>>(),
        [
            ("E", None),
            ("A", Some(1)),
            ("B", Some(1)),
            ("A", Some(2)),
            ("C", Some(3)),
            ("D", Some(3)),
            ("D", Some(4)),
            ("B", Some(4))
        ]
    );
    Ok(())
}

#[test]
fn integrity_ignores_link_destinations_and_math_but_keeps_keywords() -> io::Result<()> {
    let tmp = tempfile::tempdir()?;
    let chapter = tmp.path().join("draft.qmd");
    fs::write(
        &chapter,
        concat!(
            "---\nkeywords: [\"[@meta]\", topic]\n---\n",
            "[@A] [see @label](https://example.org/doc(a)?id=@NotHere)\n",
            "<https://example.org/?query=@NonCitation> [@B].\n",
            "$x=@False$ and $$\ny=@No\n$$ [@final]\n",
            r"\$1 [@real] and $2.50 [@sale]."
        ),
    )?;
    let report = check(&[chapter], &["meta".into(), "extra".into()]);
    assert!(report.complete());
    assert_eq!(report.missing, ["A", "label", "B", "final", "real", "sale"]);
    assert_eq!(report.uncited, ["extra"]);
    Ok(())
}

#[test]
fn integrity_verifies_project_bibliography_paths_without_opening_declarations() -> io::Result<()> {
    use reference_citation::quarto::scan::{BibliographyStatus, check_project};
    let tmp = tempfile::tempdir()?;
    let paper = tmp.path().join("draft.qmd");
    let output = tmp.path().join("refs.json");
    let keys = ["Alpha".into(), "Extra".into()];
    for spec in [
        "other.json",
        "[refs.json, other.bib]",
        "https://example.org/refs.json",
        "'{{< env REFS >}}'",
        "[]",
    ] {
        fs::write(
            &paper,
            format!("---\nbibliography: {spec}\n---\n[@Alpha]\n"),
        )?;
        let report = check_project(std::slice::from_ref(&paper), &keys, &output);
        assert_eq!(
            report.bibliography,
            BibliographyStatus::Unresolved,
            "{spec}"
        );
        assert!(report.uncited.is_empty());
        assert_eq!(report.occurrences[0].key, "Alpha");
        if spec == "other.json" {
            assert!(report.complete());
            assert_eq!(report.declarations[0].source, paper);
            assert_eq!(report.declarations[0].line, 2);
            assert_eq!(
                report.declarations[0].target,
                Some(tmp.path().join("other.json"))
            );
        }
    }
    fs::write(&paper, "---\nbibliography: ./refs.json\n---\n[@Alpha]")?;
    let report = check_project(&[paper], &keys, &output);
    assert_eq!(report.bibliography, BibliographyStatus::Confirmed);
    assert_eq!(report.uncited, ["Extra"]);
    assert!(!output.exists());
    Ok(())
}

#[test]
fn integrity_requires_matching_coverage_for_each_chapter_and_selected_inheritance() -> io::Result<()>
{
    use reference_citation::quarto::scan::{BibliographyStatus, check_project};
    let tmp = tempfile::tempdir()?;
    let folder = tmp.path().join("chapters");
    fs::create_dir(&folder)?;
    let intro = tmp.path().join("intro.qmd");
    let paper = folder.join("draft.qmd");
    let cfg = tmp.path().join("_quarto.yml");
    let refs = tmp.path().join("refs.bib");
    let extra = tmp.path().join("custom.yml");
    fs::write(&intro, "---\nbibliography: refs.bib\n---\n[@Alpha]")?;
    fs::write(&paper, "[@Beta]")?;
    fs::write(&extra, "bibliography: refs.bib\n")?;
    let mut inputs = vec![intro, paper.clone(), extra];
    let keys = ["Alpha".into(), "Beta".into(), "Extra".into()];
    let absent = check_project(&inputs, &keys, &refs);
    assert_eq!(absent.bibliography, BibliographyStatus::Unresolved);
    assert_eq!(absent.unverified, std::slice::from_ref(&paper));
    assert!(absent.uncited.is_empty());
    fs::write(&cfg, "metadata-files: [custom.yml]\n")?;
    assert!(!check_project(&inputs, &keys, &refs).complete());
    inputs.push(cfg);
    let inherited = check_project(&inputs, &keys, &refs);
    assert_eq!(inherited.bibliography, BibliographyStatus::Confirmed);
    assert_eq!(inherited.uncited, ["Extra"]);
    fs::write(&paper, "---\nbibliography: ../refs.bib\n---\n[@Beta]")?;
    assert_eq!(
        check_project(&inputs, &keys, &refs).bibliography,
        BibliographyStatus::Confirmed
    );
    fs::write(&paper, "---\nbibliography: extra.json\n---\n[@Beta]")?;
    assert_eq!(
        check_project(&inputs, &keys, &refs).bibliography,
        BibliographyStatus::Unresolved
    );
    Ok(())
}
