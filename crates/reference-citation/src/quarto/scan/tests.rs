use super::{candidates, check};
use std::{fs, io};

#[test]
fn scans_each_chapter_once_with_clusters_locators_and_suppression() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let a = dir.path().join("one.qmd");
    let b = dir.path().join("two.QMD");
    let one = "\u{feff}---\r\ntitle: Test\r\n---\r\n[@a, p. 32; -@b:2; see @z].\r\n@a [p. 4].";
    let two = "\u{8ad6}\u{6587} [@b:2].\n@z, @absent and @{a}.\n";
    fs::write(&a, one)?;
    fs::write(&b, two)?;
    let report = check(
        &[a.clone(), b.clone(), a.clone()],
        &["a".into(), "b:2".into(), "c".into()],
    );
    assert!(report.complete());
    assert_eq!(
        report
            .occurrences
            .iter()
            .map(|o| (o.key.as_str(), &o.file, o.line, o.nocite))
            .collect::<Vec<_>>(),
        [
            ("a", &a, 4, false),
            ("b:2", &a, 4, false),
            ("z", &a, 4, false),
            ("a", &a, 5, false),
            ("b:2", &b, 1, false),
            ("z", &b, 2, false),
            ("absent", &b, 2, false),
            ("a", &b, 2, false)
        ]
    );
    assert_eq!(report.missing, ["z", "absent"]);
    assert_eq!(report.uncited, ["c"]);
    assert_eq!(fs::read_to_string(a)?, one);
    assert_eq!(fs::read_to_string(b)?, two);
    Ok(())
}

#[test]
fn skips_non_citations_in_markdown() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("notes.qmd");
    let text = concat!(
        "````{python}\n[@code]\n```\n@still_code\n````\n",
        "~~~r\n@r\n~~~\n\n    [@indented]\n\n",
        "`@inline` and `` @multi\n` @tick `` then [@after].\n",
        "<!-- [@secret]\n@hidden --> [@visible] <!-- @no -->\n",
        "\\@escaped [\\@escaped2] a+b@example.org, a-@example.org.\n",
        "<https://example.org/@name> [site](https://test.org/@who)\n",
        "See @fig-1, @sec-results and @tbl-results. @Author1998.\n"
    );
    fs::write(&path, text)?;
    let report = check(&[path], &[]);
    assert!(report.complete());
    assert_eq!(report.missing, ["after", "visible", "Author1998"]);
    Ok(())
}

#[test]
fn nocite_is_tracked_separately_from_real_citations() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("test.qmd");
    let config = dir.path().join("_quarto.yml");
    fs::write(
        &path,
        "---\nauthor: 'mail@example.net'\nnocite: |\n  @a, @b\n  @absent\n---\n[@a]\n",
    )?;
    let keys = ["a".into(), "b".into(), "c".into()];
    let report = check(std::slice::from_ref(&path), &keys);
    assert!(report.complete());
    assert!(!report.all);
    assert_eq!(report.uncited, ["c"]);
    assert_eq!(report.missing, ["absent"]);
    assert_eq!(
        report
            .occurrences
            .iter()
            .map(|o| (o.line, o.nocite))
            .collect::<Vec<_>>(),
        [(4, true), (4, true), (5, true), (7, false)]
    );
    fs::write(&config, "nocite: '@*'\n")?;
    let all = check(&[path, config], &keys);
    assert!(all.complete());
    assert!(all.all);
    assert_eq!(all.occurrences.len(), 4);
    assert!(all.uncited.is_empty());
    assert_eq!(all.missing, ["absent"]);
    Ok(())
}

#[test]
fn incomplete_reads_never_label_records_as_uncited() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let readable = dir.path().join("one.qmd");
    let unavailable = dir.path().join("two.qmd");
    let keys = ["a".into()];
    fs::write(&readable, "[@unknown]")?;
    let result = check(&[readable.clone(), unavailable.clone()], &keys);
    assert!(!result.complete());
    assert_eq!(result.incomplete, std::slice::from_ref(&unavailable));
    assert_eq!(result.missing, ["unknown"]);
    assert!(result.uncited.is_empty());
    for text in [
        "---\ntitle: missing end",
        "```rust\n@code",
        "<!--",
        "`@literal",
        "{{< include chapter.qmd >}}",
        "[@{broken",
    ] {
        fs::write(&readable, text)?;
        let result = check(std::slice::from_ref(&readable), &keys);
        assert!(!result.complete(), "{text}");
        assert!(result.uncited.is_empty());
    }
    fs::write(&unavailable, [0xff, 0xfe])?;
    assert!(!check(&[unavailable], &keys).complete());
    for paths in [vec![], vec![dir.path().to_owned()]] {
        let result = check(&paths, &keys);
        assert!(!result.complete());
        assert!(result.uncited.is_empty());
    }
    Ok(())
}

#[test]
fn finds_only_local_bibliographies_from_explicit_yaml_or_frontmatter() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("chapter.qmd");
    let config = dir.path().join("_quarto.yaml");
    let refs = dir.path().join("folder/refs #1.bib");
    let json = dir.path().join("sources.json");
    fs::write(
        &file,
        "---\nbibliography: ['folder/refs #1.bib', \"sources.json\"] # x\n---\nbibliography: wrong.bib\n",
    )?;
    assert_eq!(candidates(&file)?, [refs.clone(), json.clone()]);
    fs::write(
        &config,
        "format:\n  bibliography: wrong.bib\nbibliography:\n  - 'folder/refs #1.bib'\n  - sources.json\n  - sources.json\n  - https://test.org/remote.bib\n  - //server/share.json\n  - notes.md\n",
    )?;
    assert_eq!(candidates(&config)?, [refs, json.clone()]);
    fs::write(&config, "bibliography: sources.json # file\n")?;
    assert_eq!(candidates(&config)?, [json]);
    fs::write(&file, "bibliography: physical.bib\n")?;
    assert!(candidates(&file)?.is_empty());
    assert!(!dir.path().join("sources.json").exists());
    assert!(candidates(&dir.path().join("missing.qmd")).is_err());
    Ok(())
}

#[test]
fn reads_wrapped_yaml_lists_with_comments_and_original_line_numbers() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let file = dir.path().join("chapter.qmd");
    fs::write(
        &file,
        concat!(
            "---\nbibliography: [ # sources\n",
            "  O'Brien.bib, 'O''Brien, #2.json',\n",
            "  \"third.bib\" # explanation\n]\n",
            "nocite: ['@first', # @ignored\n",
            "  '@second'] # @ignored\n---\n[@body]\n"
        ),
    )?;
    assert_eq!(
        candidates(&file)?,
        ["O'Brien.bib", "O'Brien, #2.json", "third.bib"].map(|name| dir.path().join(name))
    );
    let report = check(&[file], &["first".into(), "second".into()]);
    assert!(report.complete());
    assert_eq!(report.missing, ["body"]);
    assert!(report.uncited.is_empty());
    assert_eq!(
        report
            .occurrences
            .iter()
            .map(|o| (o.line, o.nocite))
            .collect::<Vec<_>>(),
        [(6, true), (7, true), (9, false)]
    );
    Ok(())
}

#[test]
fn malformed_flow_lists_never_hide_uncertainty() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("chapter.qmd");
    for value in [
        "['@a' # unfinished",
        "['@a'] '@b'",
        "['@a'\n  '@b']",
        "['@a',, '@b']",
    ] {
        fs::write(&path, format!("---\nnocite: {value}\n---\n"))?;
        let report = check(std::slice::from_ref(&path), &["b".into()]);
        assert!(!report.complete(), "{value}");
        assert!(report.uncited.is_empty());
    }
    Ok(())
}

#[test]
fn reports_known_citations_but_never_follows_includes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("chapter.qmd");
    fs::write(dir.path().join("other.qmd"), "[@not-selected]")?;
    fs::write(&path, "[@first]\n{{< include other.qmd >}}\n[@last]\n")?;
    let result = check(&[path], &["pending".into()]);
    assert!(!result.complete());
    assert_eq!(result.missing, ["first", "last"]);
    assert!(result.uncited.is_empty());
    Ok(())
}

#[test]
fn quoted_fences_and_mailto_targets_are_not_references() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("chapter.qmd");
    fs::write(
        &path,
        "> ~~~python\n> @decorator\n> ~~~\n> [@cited]\n[mail](mailto:info+test@example.org)\n",
    )?;
    let result = check(&[path], &[]);
    assert!(result.complete());
    assert_eq!(result.missing, ["cited"]);
    Ok(())
}

#[test]
fn distinguishes_nested_lists_quotes_and_paragraphs_from_indented_code() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("nested.qmd");
    let draft = concat!(
        "- A\n",
        "    - [@Aoki2024]\n",
        "        1. [@inner]\n",
        "\n",
        "               [@code]\n",
        "\n",
        "    - > [@quoted]\n",
        "      >\n",
        "      >     [@code]\n",
        "\n",
        "> 1. First\n",
        ">     - [@quote-list]\n",
        "\n",
        "Paragraph\n",
        "    [@continuation]\n",
        "\n",
        "    - [@code]\n",
        "\n",
        "* First\n",
        "\t- [@tab]\n",
    );
    fs::write(&path, draft)?;
    let result = check(&[path], &["Aoki2024".into(), "not-cited".into()]);
    assert!(result.complete());
    assert_eq!(
        result
            .occurrences
            .iter()
            .map(|hit| (hit.key.as_str(), hit.line))
            .collect::<Vec<_>>(),
        [
            ("Aoki2024", 2),
            ("inner", 3),
            ("quoted", 7),
            ("quote-list", 12),
            ("continuation", 15),
            ("tab", 20)
        ]
    );
    assert_eq!(result.uncited, ["not-cited"]);
    Ok(())
}

#[test]
fn respects_fancy_lists_lazy_continuations_and_heading_boundaries() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("nested.qmd");
    for (text, count) in [
        ("a. Intro\n\n    - [@nested]", 1),
        ("A.  Intro\n\n    - [@nested]", 1),
        ("(1) Intro\n\n    - [@nested]", 1),
        ("iv. Intro\n\n    - [@nested]", 1),
        ("> Intro\n    [@nested]", 1),
        ("1.   Intro\n    [@nested]", 1),
        ("A. Initial\n\n    [@code]", 0),
        ("## Header\n    [@code]", 0),
        ("Intro\n# continuation\n    [@nested]", 1),
        ("> Intro\n\n    [@code]", 0),
    ] {
        fs::write(&path, text)?;
        let report = check(std::slice::from_ref(&path), &["nested".into()]);
        assert!(report.complete(), "{text}");
        assert_eq!(report.occurrences.len(), count, "{text}");
        assert!(report.missing.is_empty(), "{text}");
        assert_eq!(report.uncited.is_empty(), count == 1, "{text}");
    }
    Ok(())
}

#[test]
fn fences_inside_lists_do_not_hide_later_evidence_or_expand_includes() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("nested.qmd");
    let draft = concat!(
        "- A\n",
        "\n",
        "    ```{r}\n",
        "    [@code]\n",
        "    {{< include hidden.qmd >}}\n",
        "    ```\n",
        "    - [@read]\n",
        "\n",
        "> - ~~~\n",
        ">   [@code]\n",
        ">   ~~~\n",
        "> - [@visible]\n",
    );
    fs::write(&path, draft)?;
    let result = check(std::slice::from_ref(&path), &[]);
    assert!(result.complete());
    assert_eq!(result.missing, ["read", "visible"]);
    fs::write(
        &path,
        format!("{draft}\n- A\n    - {{{{< include omitted.qmd >}}}}\n- [@after]"),
    )?;
    let partial = check(&[path], &["omitted".into()]);
    assert!(!partial.complete());
    assert!(partial.uncited.is_empty());
    assert_eq!(partial.missing, ["read", "visible", "after"]);
    Ok(())
}

#[test]
fn continued_footnotes_definitions_and_examples_keep_their_citations() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    let keys = ["Bar".into(), "Foo".into(), "Code".into()];
    for body in [
        "[^one]: A note\n\n    A second paragraph [@Foo].",
        "[^one]:\n    A note\n\n    A second paragraph [@Foo].",
        "Term\n\n:   A definition\n\n    A continuation [@Foo].",
        "Term\n~   A definition\n\n    A continuation [@Foo].",
        "(@)  Example.\n\n    Continuation [@Foo].",
        "(@example)  Example.\n\n    Continuation [@Foo].",
    ] {
        let text = format!(
            "---\nbibliography: refs.json\n---\nA note.[^one] and [@Bar].\n\n{body}\n\n        [@Code]\n"
        );
        fs::write(&path, text)?;
        let result = super::check_project(
            std::slice::from_ref(&path),
            &keys,
            &dir.path().join("refs.json"),
        );
        assert!(result.complete(), "{body}");
        assert_eq!(result.uncited, ["Code"], "{body}");
        assert_eq!(result.occurrences[1].key, "Foo");
        assert_eq!(result.occurrences[1].line, 5 + body.lines().count());
    }
    Ok(())
}

#[test]
fn unknown_metadata_with_citations_never_permits_removal() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    fs::write(
        &path,
        "---\nbibliography: refs.json\ncustom: 'See [@Meta]'\n---\n[@Body]",
    )?;
    let report = super::check_project(&[path], &["Meta".into()], &dir.path().join("refs.json"));
    assert!(report.uncited.is_empty());
    assert!(!report.complete());
    assert_eq!(report.missing, ["Body"]);
    Ok(())
}

#[test]
fn retain_numeric_locators_per_work_but_never_copy_private_prose() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    fs::write(
        &path,
        concat!(
            "[@Alpha, p. 45; -@Beta, chap. 3; @Gamma, sec. 2.1]\n",
            "@Alpha [pp. 7-9; @Beta, 22] [@Delta, private notes] @Alpha, 2026\n",
            "[@Alpha, {p. 42}, not public; @Alpha, p. 99, private]"
        ),
    )?;
    let result = check(&[path], &[]);
    assert_eq!(
        result
            .occurrences
            .iter()
            .map(|hit| hit.locator.as_deref())
            .collect::<Vec<_>>(),
        [
            Some("p. 45"),
            Some("chap. 3"),
            Some("sec. 2.1"),
            Some("pp. 7-9"),
            Some("22"),
            None,
            None,
            Some("p. 42"),
            Some("p. 99")
        ]
    );
    Ok(())
}

#[test]
fn working_records_accept_only_bounded_literal_citation_tokens() {
    for key in ["a", "Author-2010", "\u{5c71}\u{7530}2024"] {
        assert!(super::observed_key(key));
    }
    for key in [
        "",
        "fig-A",
        "*",
        "{a}",
        "a b",
        "a,b",
        "a\n",
        "a--b",
        "\u{5c71}#",
    ] {
        assert!(!super::observed_key(key));
    }
    assert!(!super::observed_key(&"a".repeat(1025)));
}

#[test]
fn punctuation_between_keys_is_a_boundary_but_urls_and_mail_are_not() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    fs::write(
        &path,
        concat!(
            "@alpha/@beta and @alpha+@beta, +@gamma and author/@delta.\n",
            "a+@example.org x@y.org https://site.org/@person\n",
            "[uri](https://site.org/@name) <https://test.org/@id>\n\n",
            "[target]: https://site.org/?ref=@label\n"
        ),
    )?;
    let result = check(&[path], &["alpha".into(), "beta".into()]);
    assert!(result.complete());
    assert_eq!(result.missing, ["gamma", "delta"]);
    assert_eq!(result.positions, 6);
    assert!(result.uncited.is_empty());
    Ok(())
}

#[test]
fn raw_html_example_numbers_and_math_are_distinct_from_prose() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    fs::write(
        &path,
        concat!(
            "See (@s1) below.\n\n(@s1) All [@alpha].\n\nSee (@s1), @s1 or (@other).\n",
            "[@s1] is a real citation.\n",
            "<pre class=\"foo\">[@code]</pre> [@beta]\n",
            "<PRE>\n[@code]\n</PRE>\n",
            "<script>let x = '[@code]'</script>\n",
            "<span data-x=\">@code\">[@gamma]</span>\n",
            "![Figure](figure.png){fig-alt=\"[@code]\"}\n",
            "$x\n + @code$ and [@delta].\n",
            "~~~\n(@notexample) This is code.\n~~~\nSee (@notexample).\n",
        ),
    )?;
    let result = check(&[path], &[]);
    assert!(result.complete());
    assert_eq!(
        result.missing,
        [
            "alpha",
            "other",
            "s1",
            "beta",
            "gamma",
            "delta",
            "notexample"
        ]
    );
    assert_eq!(result.positions, 7);
    Ok(())
}

#[test]
fn capture_numeric_page_lists_across_lines_without_free_text() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    fs::write(
        &path,
        concat!(
            "[@a, pp. 26, 31-32, 77, private prose; @b, p. 2]\n",
            "[@a, pp. 26,\n 31-32, private]\n",
            "[@a,\n p. 52] @b\n [p. 44]\n",
        ),
    )?;
    let result = check(&[path], &[]);
    assert!(result.complete());
    let locations = result
        .occurrences
        .iter()
        .map(|o| (o.line, o.locator.as_deref()))
        .collect::<Vec<_>>();
    assert_eq!(
        locations,
        [
            (1, Some("pp. 26, 31-32, 77")),
            (1, Some("p. 2")),
            (2, Some("pp. 26, 31-32")),
            (4, Some("p. 52")),
            (5, Some("p. 44")),
        ]
    );
    Ok(())
}

#[test]
fn uncertain_prose_suppresses_absence_even_when_bibliography_matches() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    for body in ["<pre>[@a]", "[@a] {{< include more.qmd >}}", "~~~"] {
        fs::write(&path, format!("---\nbibliography: refs.json\n---\n{body}"))?;
        let result = super::check_project(
            std::slice::from_ref(&path),
            &["b".into()],
            &dir.path().join("refs.json"),
        );
        assert!(!result.complete(), "{body}");
        assert!(result.uncited.is_empty());
        assert_eq!(result.bibliography, super::BibliographyStatus::Confirmed);
    }
    Ok(())
}

#[test]
fn author_citations_are_not_reported_as_unused_or_confused_with_email() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    for author in [
        "author: \"Text by @alpha\"",
        "author:\n  - name: \"@alpha\"\n    email: name@example.org",
    ] {
        fs::write(
            &path,
            format!("---\nbibliography: refs.json\n{author}\n---\nBody"),
        )?;
        let report = super::check_project(
            std::slice::from_ref(&path),
            &["alpha".into(), "beta".into()],
            &dir.path().join("refs.json"),
        );
        assert!(report.complete());
        assert_eq!(report.uncited, ["beta"]);
        assert!(report.missing.is_empty());
    }
    Ok(())
}

#[test]
fn detects_both_adjacent_citations_without_confusing_email_or_hyphenated_keys() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    fs::write(
        &path,
        concat!(
            "---\nbibliography: refs.json\n---\n",
            "@alpha-@Unknown and @alpha-@{beta} and [@alpha; -@beta].\n",
            "@alpha-beta, [-@known] a-@example.org `@a-@b` $@c-@d$ <!-- @x-@y --> @fig-a\n",
        ),
    )?;
    let report = super::check_project(
        &[path],
        &[
            "alpha".into(),
            "beta".into(),
            "alpha-beta".into(),
            "known".into(),
        ],
        &dir.path().join("refs.json"),
    );
    assert!(report.complete());
    assert_eq!(report.missing, ["Unknown"]);
    assert!(report.uncited.is_empty());
    assert_eq!(
        report
            .occurrences
            .iter()
            .map(|hit| (hit.key.as_str(), hit.line))
            .collect::<Vec<_>>(),
        [
            ("alpha", 4),
            ("Unknown", 4),
            ("alpha", 4),
            ("beta", 4),
            ("alpha", 4),
            ("beta", 4),
            ("alpha-beta", 5),
            ("known", 5)
        ]
    );
    Ok(())
}

#[test]
fn page_lists_span_multiple_lines_without_capturing_text_or_following_citations() -> io::Result<()>
{
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    fs::write(
        &path,
        concat!(
            "[@alpha, pp. 4,\n5,\n6; @beta,\n p.\n 9, private prose]\n",
            "@alpha\r\n [pp. 6,\r\n 7,\r\n 8] 55\n[@other]",
        ),
    )?;
    let report = check(&[path], &[]);
    assert!(report.complete());
    assert_eq!(
        report
            .occurrences
            .iter()
            .map(|hit| (hit.line, hit.locator.as_deref()))
            .collect::<Vec<_>>(),
        [
            (1, Some("pp. 4, 5, 6")),
            (3, Some("p. 9")),
            (6, Some("pp. 6, 7, 8")),
            (10, None)
        ]
    );
    Ok(())
}

#[test]
fn never_confirm_a_truncated_multiline_locator() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    for locator in [
        format!("{}5]", "4,\n".repeat(100)),
        "6,\n\n4]".into(),
        "4,\n5".into(),
    ] {
        fs::write(&path, format!("Intro\n[@alpha, pp. {locator}"))?;
        let report = check(std::slice::from_ref(&path), &["other".into()]);
        assert!(!report.complete());
        assert_eq!(report.interrupted.get(&path), Some(&2));
        assert!(report.uncited.is_empty());
        assert!(report.occurrences.iter().all(|hit| hit.locator.is_none()));
    }
    Ok(())
}

#[test]
fn unseparated_bracketed_citations_preserve_evidence_but_require_review() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    fs::write(&path, "Intro\n[@alpha-@beta]\n[@later]")?;
    let report = check(
        std::slice::from_ref(&path),
        &["alpha".into(), "uncited".into()],
    );
    assert_eq!(report.missing, ["beta", "later"]);
    assert!(!report.complete());
    assert!(report.uncited.is_empty());
    assert_eq!(report.interrupted.get(&path), Some(&2));
    fs::write(&path, "Intro\n[@alpha; -@beta]\n[@later]")?;
    let fixed = check(&[path], &["alpha".into(), "uncited".into()]);
    assert!(fixed.complete());
    assert_eq!(fixed.uncited, ["uncited"]);
    assert_eq!(fixed.missing, ["beta", "later"]);
    Ok(())
}

#[test]
fn wrapped_narrative_group_preserves_ordinal_across_just_one_soft_break() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    for (source, positions) in [
        ("@alpha\n[p. 32; @beta]", 1),
        ("@alpha  \r\n   [p. 32; @beta]", 1),
        ("@alpha\n\n[p. 32; @beta]", 2),
        ("@alpha and\n[p. 32; @beta]", 2),
        ("@alpha\ntext [p. 32; @beta]", 2),
        ("@alpha\n- [p. 32; @beta]", 2),
        ("@alpha\n[link](https://example.org) [@beta]", 2),
    ] {
        fs::write(&path, source)?;
        let report = check(std::slice::from_ref(&path), &[]);
        assert!(report.complete(), "{source}");
        assert_eq!(report.positions, positions, "{source}");
        assert_eq!(report.occurrences[1].position, Some(positions), "{source}");
        assert_eq!(
            report.occurrences[0].locator.as_deref(),
            (positions == 1).then_some("p. 32"),
            "{source}"
        );
    }
    Ok(())
}

#[test]
fn unfinished_citation_group_does_not_hide_later_evidence_or_infer_absence() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    for tail in ["", "\n\nAfter [@later]", "\n  \nAfter [@later]"] {
        fs::write(&path, format!("Intro\n[@alpha, p. 32; @beta{tail}"))?;
        let report = check(std::slice::from_ref(&path), &["other".into()]);
        assert!(!report.complete());
        assert!(report.uncited.is_empty());
        assert_eq!(report.interrupted.get(&path), Some(&2));
        assert_eq!(&report.missing[..2], ["alpha", "beta"]);
        if !tail.is_empty() {
            assert_eq!(report.missing[2], "later");
        }
    }
    fs::write(&path, "Intro [a literal\n\nAfter [@known]")?;
    let clean = check(&[path], &["other".into()]);
    assert!(clean.complete());
    assert_eq!(clean.uncited, ["other"]);
    Ok(())
}

#[test]
fn explicit_keys_after_punctuation_are_not_email_and_attributes_are_not_prose() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("manuscript.qmd");
    fs::write(
        &path,
        concat!(
            "# Results {title=\"[@hidden]\"}\n\n",
            "[Text]{.mark title=\"brace } [@hidden]\"} [@visible]\n",
            "\u{672c}\u{6587}-@{missing} text+@{other} my-@example.com\n",
            "![here](figure.png){alt='[@hidden]'}\n"
        ),
    )?;
    let report = check(&[path], &["visible".into(), "hidden".into()]);
    assert!(report.complete());
    assert_eq!(report.missing, ["missing", "other"]);
    assert_eq!(report.uncited, ["hidden"]);
    assert_eq!(report.positions, 3);
    Ok(())
}

#[test]
fn unbraced_annotation_would_leak_into_quarto_output() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("paper.qmd");
    let id = "rsehp42w6ebgxhjaw7z3sc5xfbm";
    fs::write(&path, format!("[@{id}--visible]"))?;
    assert!(!check(&[path], &[id.into()]).complete());
    Ok(())
}

#[test]
fn labeled_ids_only_count_the_identity_and_preserve_group_and_page() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("project.qmd");
    let id = "rsehp42w6ebgxhjaw7z3sc5xfbm";
    fs::write(
        &path,
        format!("[@{{{id}--\u{5c71}\u{7530}-2026}}, p. 7; @other] and [@{{{id}--Yamada}}]."),
    )?;
    let report = check(&[path], &[id.into(), "other".into()]);
    assert!(report.complete());
    assert!(report.missing.is_empty());
    assert_eq!(
        report
            .occurrences
            .iter()
            .map(|o| o.key.as_str())
            .collect::<Vec<_>>(),
        [id, "other", id]
    );
    assert_eq!(report.occurrences[0].locator.as_deref(), Some("p. 7"));
    assert_eq!(report.positions, 2);
    Ok(())
}
