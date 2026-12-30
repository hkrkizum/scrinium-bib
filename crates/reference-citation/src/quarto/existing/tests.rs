use super::{MAX_BYTES, baseline, keys, merge};
use crate::{Result, quarto::Format::*};

const EXTRA: &str = r#"[{"type":"book","id":"second","title":"A second book"}]"#;

#[test]
fn csl_preserves_bom_order_line_endings_free_fields_and_raw_numeric_ids() -> Result<()> {
    let input = concat!(
        "\u{feff} [\r\n",
        r#" {"id":42,"type":"book","custom":{"id":44,"raw":" ]  [ "}},"#,
        r#" {"type":"article-journal","id":"First","untouched":1.200e4}"#,
        "\r\n ] \r\n"
    );
    assert_eq!(keys(CslJson, input)?, ["42", "First"]);
    let appended = merge(CslJson, input, EXTRA)?;
    assert!(appended.starts_with(input.trim_end_matches("\r\n ] \r\n")));
    assert_eq!(keys(CslJson, &appended)?, ["42", "First", "second"]);
    let original = baseline(CslJson, &appended, input.len())?;
    assert_eq!(original, input);
    assert_eq!(merge(CslJson, &original, EXTRA)?, appended);
    let revised = merge(CslJson, &original, &EXTRA.replace("second", "third"))?;
    assert_eq!(keys(CslJson, &revised)?, ["42", "First", "third"]);
    assert_eq!(merge(CslJson, &original, "")?, input);
    assert_eq!(merge(CslJson, &original, "[]\n")?, input);
    Ok(())
}

#[test]
fn csl_handles_an_empty_array_and_rejects_invalid_or_ambiguous_keys() -> Result<()> {
    for input in ["[]", "[ \n ]\r\n", "\u{feff} [ ] "] {
        let updated = merge(CslJson, input, EXTRA)?;
        assert_eq!(keys(CslJson, &updated)?, ["second"]);
        assert_eq!(baseline(CslJson, &updated, input.len())?, input);
    }
    for bad in [
        "",
        "[] trailing",
        "[]]",
        "{}",
        "[null]",
        r#"[{"id":"one"}]"#,
        r#"[{"id":{},"type":"book"}]"#,
        r#"[{"id":"one","type":"  "}]"#,
        r#"[{"type":"article"}]"#,
        r#"[{"id":"one","type":"book","id":"two"}]"#,
        r#"[{"id":42,"type":"book"},{"id":"42","type":"book"}]"#,
        r#"[{"id":"fig-1","type":"book"}]"#,
        r#"[{"id":"\u5c71","type":"book"}]"#,
        r#"[["one","book"]]"#,
        r#"[{"id":"one","type":"book"},]"#,
        r#"[{"id":"one","type":"book"}{"id":"two","type":"book"}]"#,
        r#"[{"id":"one","type":"book","custom":{"x":"\z"}}]"#,
        r#"[{"id":"one","type":"book","custom":falsee}]"#,
    ] {
        assert!(keys(CslJson, bad).is_err(), "{bad}");
        assert!(merge(CslJson, bad, EXTRA).is_err(), "{bad}");
        assert!(merge(CslJson, EXTRA, bad).is_err() || bad.is_empty());
    }
    assert!(merge(CslJson, EXTRA, EXTRA).is_err());
    Ok(())
}

#[test]
fn bib_handles_directives_quoted_at_signs_comments_and_literal_tex() -> Result<()> {
    let input = concat!(
        "\u{feff}% @article{ignored,}\r\n",
        "@Comment{an @book{hidden, title = {x}}}\r\n",
        "@STRING(month = \"late \" # jan)\r\n",
        "@Preamble{ \"macro\" }\r\n",
        r#"@article{item:1, title={example @book{not-an-entry} \} 30% },"#,
        "\r\n  month = month, % an inner comment\n",
        r#"  doi = "10.9999/quoted{a"b}end" }"#,
        "\r\n@book( other , field = {A (test)}, year=2026, )",
        "\r\n% ignore this without newline"
    );
    for fmt in [BibLaTex, BibTex] {
        assert_eq!(keys(fmt, input)?, ["item:1", "other"]);
        let updated = merge(fmt, input, "@misc{second, title = {{ABC}}}\n")?;
        assert!(updated.starts_with(input));
        assert_eq!(keys(fmt, &updated)?, ["item:1", "other", "second"]);
        assert_eq!(baseline(fmt, &updated, input.len())?, input);
        assert_eq!(merge(fmt, input, "")?, input);
        assert_eq!(keys(fmt, &merge(fmt, "", "@book{book,}")?)?, ["book"]);
    }
    Ok(())
}

#[test]
fn bib_rejects_unclosed_or_ambiguous_boundaries_and_dialect_collisions() -> Result<()> {
    for bad in [
        "plain text",
        "[]",
        "@book{missing",
        "@article{, title={test}}",
        "@book{@home,}",
        "@book{x, title}",
        "@book{x, title=}",
        "@book{x, title={unclosed}",
        "@book{x, title=\"abc}",
        "@book{x, year=2020 title={Missing comma}}",
        "@book{x, year=2020 # }",
        "@book{x, title={a})",
        "@book{x, title={a}} @book{x,}",
        "@book{x, title={a}} \0",
        "@book{x, title={a}, ids={one,two}}",
        "@string{x=}",
        "@comment{unclosed",
    ] {
        assert!(keys(BibLaTex, bad).is_err(), "{bad}");
        assert!(merge(BibTex, bad, "@book{new,}").is_err(), "{bad}");
    }
    assert!(merge(BibTex, "@book{One,}", "@article{one,}").is_err());
    let both = merge(BibLaTex, "@book{One,}", "@article{one,}")?;
    assert_eq!(keys(BibLaTex, &both)?, ["One", "one"]);
    assert!(keys(BibTex, &both).is_err());
    Ok(())
}

#[test]
fn length_limits_and_invalid_offsets_fail_without_truncating_input() {
    assert!(baseline(CslJson, EXTRA, usize::MAX).is_err());
    assert!(baseline(CslJson, "[]\r\n", 1).is_err());
    assert!(baseline(BibTex, "%\u{e9}", 2).is_err());
    let huge = " ".repeat(MAX_BYTES + 1);
    assert!(keys(BibLaTex, &huge).is_err());
    assert!(merge(BibTex, "", &huge).is_err());
}

#[test]
fn integrity_csl_aliases_reserve_keys_but_are_not_exportable_ids() -> Result<()> {
    let source = r#"[{"type":"book","id":"NewA","other-ids":"OldA OldB"}]"#;
    assert_eq!(keys(CslJson, source)?, ["NewA"]);
    assert_eq!(
        keys(CslJson, &merge(CslJson, source, EXTRA)?)?,
        ["NewA", "second"]
    );
    for id in ["OldA", "OldB", "NewA"] {
        let added = EXTRA.replace("second", id);
        assert!(merge(CslJson, source, &added).is_err(), "{id}");
        assert!(merge(CslJson, &added, source).is_err(), "{id}");
    }
    for aliases in ["NewA", "OldA OldA", "fig-1", "@bad"] {
        assert!(keys(CslJson, &source.replace("OldA OldB", aliases)).is_err());
    }
    for unsupported in ["[]", "null", "123", "{}"] {
        assert!(keys(CslJson, &source.replace("\"OldA OldB\"", unsupported)).is_err());
    }
    Ok(())
}

#[test]
fn integrity_case_variants_of_other_ids_cannot_evade_collision_checks() -> Result<()> {
    let source = r#"[{"type":"book","id":"NewA","OtHeR-IDs":"OldA second"}]"#;
    assert_eq!(keys(CslJson, source)?, ["NewA"]);
    assert!(merge(CslJson, source, EXTRA).is_err());
    let duplicate = source.replace(r#""OtHeR-IDs""#, r#""other-ids":"legacy","OtHeR-IDs""#);
    assert!(keys(CslJson, &duplicate).is_err());
    Ok(())
}
