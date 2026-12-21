use reference_citation::similarity::score;

#[test]
fn either_pasted_output_can_match_and_empty_inputs_are_not_matches() {
    let cite = "(Rowan et al., 2024)";
    let entry = "Rowan M, Orchid S. An example. J Fict Arch. 2024;8:143-9.";
    assert_eq!(score(" \n\t\u{3000}", cite, entry), 0);
    assert_eq!(score(entry, "", ""), 0);
    assert_eq!(score(cite, cite, entry), 100);
    assert_eq!(score(entry, cite, entry), 100);
    assert!(score("unrelated sentence", cite, entry) < 50);
}

#[test]
fn numbers_change_without_losing_bracket_style_or_ranges() {
    for (example, preferred, alternative) in [
        ("[32]", "[1]", "(32)"),
        ("(12, 15\u{2013}18)", "(1)", "[12,15-18]"),
        ("[32-35]", "[1-4]", "[1,2]"),
        ("\u{b9}\u{b2}", "\u{2074}", "12"),
        ("<sup>37</sup>", "^1", "[37]"),
        ("12", "1", "\u{b9}"),
    ] {
        let good = score(example, preferred, "");
        assert!(good >= 75, "{example}: {good}");
        assert!(
            good > score(example, alternative, ""),
            "{example}: {preferred}"
        );
    }
    assert!(score("\u{b9}", "1", "") > score("\u{b9}", "[1]", ""));
}

#[test]
fn author_year_uses_punctuation_instead_of_literal_metadata() {
    let pasted = "(Indigo et al., 1997a)";
    let good = score(pasted, "(Rowan et al., 2024)", "");
    assert!(good >= 80);
    assert!(good > score(pasted, "(Indigo et al. 1997a)", ""));
    assert!(good > score(pasted, "(Indigo, 1997a)", ""));
    assert!(good > score(pasted, "(1)", "1. Indigo et al. 1997a."));
}

#[test]
fn numeric_bibliographies_compare_field_order_dates_pages_and_access_forms() {
    let pasted = "32. Hazel P, Moss T. Observations in a synthetic forest. J Test Stud. 2012;8(1):53-9. doi:10.0000/xy";
    let nlm = "1. Rowan M, Orchid S. Lunar archives. J Fict Arch. 2024;112(9):142\u{2013}9. doi:10.0000/sample";
    let alternatives = [
        "32. Hazel P, Moss T. Observations in a synthetic forest. J Test Stud 8, 53-59 (2012).",
        "Hazel, P., & Moss, T. (2012). Observations. J Test Stud, 8(1), 53-59. https://doi.org/10.0000/xy",
        "[32] Hazel P, Moss T. Observations. J Test Stud. 2012;8(1):53-9. doi:10.0000/xy",
        "32. Hazel P, Moss T. Observations. J Test Stud. 2012;8(1):53-9. https://doi.org/10.0000/xy",
    ];
    let best = score(pasted, "(1)", nlm);
    assert!(best >= 80);
    for entry in alternatives {
        assert!(best > score(pasted, "(1)", entry), "{entry}");
    }
}

#[test]
fn japanese_width_spaces_dashes_and_latin_case_are_normalized() {
    assert_eq!(
        score("\u{ff08}\u{ff11}\u{ff0c}\u{ff12}\u{ff09}", "(1,2)", ""),
        100
    );
    assert_eq!(
        score(
            "  ROWAN\u{a0}M\u{3002}\u{3000}2024\u{ff1b}8\u{ff1a}142\u{2013}9\u{ff0e}",
            "",
            "Rowan M. 2024;8:142-9."
        ),
        100
    );
    let pasted = "\u{ff08}13\u{ff09} \u{67b6}\u{7a7a}\u{3002} \u{8a18}\u{9332}\u{3002} 1999\u{3001}\u{5dfb} 3\u{ff0c} 45-9.";
    let japanese = "(1) \u{7814}\u{7a76}\u{73ed}. \u{6708}\u{9762}. 2024, \u{5dfb} 9, 42-7.";
    assert!(score(pasted, "(1)", japanese) > score(pasted, "(1)", "1. A. B. 1999;3:45-9."));
}

#[test]
fn very_long_pastes_and_untrusted_markup_do_not_dominate_work() {
    let huge = "Lunar. 2024;8:13-16. ".repeat(100_000);
    let value = score(&huge, "(Rowan, 2024)", &huge);
    assert_eq!(value, 100);
    assert!(score("[]", "(Rowan, 2024)", "") < 50);
}
