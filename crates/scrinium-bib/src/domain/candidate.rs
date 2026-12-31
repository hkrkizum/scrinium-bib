//! Numeric proposals must preserve the unmodified quote and require review.

/// Return the exact decimal substring and whether to flag a possible unit
/// mismatch. Group separators, ranges and Unicode signs require manual input.
pub fn number<'a>(quote: &'a str, unit: &str) -> Option<(&'a str, bool)> {
    let first = quote.find(|c: char| c.is_ascii_digit())?;
    let prefix = quote[..first].trim_end_matches('.');
    let start = prefix.strip_suffix(['-', '+']).unwrap_or(prefix).len();
    if quote[..start].trim_end().ends_with(['-', '+', '\u{2212}'])
        || quote[..start].ends_with(|c: char| {
            c.is_alphanumeric() || matches!(c, '\u{2212}' | '-' | '+' | '.' | ',')
        })
    {
        return None;
    }
    let end = quote.rfind(|c: char| c.is_ascii_digit())? + 1;
    let raw = &quote[start..end];
    let n = raw.parse::<f64>().ok()?;
    let significant = raw.split(['e', 'E']).next()?;
    if !n.is_finite() || (n == 0.0 && significant.chars().any(|c| matches!(c, '1'..='9'))) {
        return None;
    }
    let suffix = quote[end..].trim().trim_end_matches(['.', ',', ';', ')']);
    let people = matches!(unit, "people" | "participants" | "\u{4eba}")
        && matches!(suffix, "participants" | "people" | "\u{4eba}");
    Some((raw, !suffix.is_empty() && suffix != unit && !people))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_number_is_a_proposal_never_a_unit_conversion() {
        assert_eq!(number("120 participants", "people"), Some(("120", false)));
        assert_eq!(number(" -42.5 kg", "kg"), Some(("-42.5", false)));
        assert_eq!(number("3.5 weeks", "days"), Some(("3.5", true)));
        assert_eq!(number("n = 120", ""), Some(("120", false)));
        assert_eq!(number("60%", "%"), Some(("60", false)));
        assert_eq!(number("2.0e-3 mg", "mg"), Some(("2.0e-3", false)));
    }

    #[test]
    fn preserve_the_exact_signed_decimal_in_multilingual_quotes() {
        assert_eq!(
            number("\u{4f53}\u{91cd}: +0.050 kg.", "kg"),
            Some(("+0.050", false))
        );
        assert_eq!(number("120\u{4eba}", "people"), Some(("120", false)));
    }

    #[test]
    fn do_not_silently_choose_a_number_or_flip_a_sign() {
        for text in [
            "10-20",
            "n=10, age 20",
            "120 (38%)",
            "1,200",
            "12 / 16",
            "none",
            "\u{2212}12",
            "1,5 kg",
            "2026-01-01",
            "2e999",
            "p53",
            "- 12",
            "\u{2212} 12",
            "1e-999",
            ",5",
            "n=120.5.6",
        ] {
            assert_eq!(number(text, ""), None, "{text}");
        }
    }
}
