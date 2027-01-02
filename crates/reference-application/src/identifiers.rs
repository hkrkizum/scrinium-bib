//! Stable comparison keys for lookup, duplicate review and publication.
//! Preserve the original spelling and significant leading zeros in the record.

use unicode_normalization::UnicodeNormalization;

/// Normalize compatibility forms and letter case without folding separators.
pub fn normalized(text: &str) -> String {
    if text.is_ascii() {
        return text.to_ascii_lowercase();
    }
    // Lowercasing can make combining marks composable (e.g. j + caron).
    text.nfkc().flat_map(char::to_lowercase).nfc().collect()
}

/// Compare exact text fields without surrounding whitespace.
pub fn trimmed(text: &str) -> String {
    normalized(text).trim().to_owned()
}

/// Compare PMIDs independently of the optional label and number width.
pub fn pmid(text: &str) -> String {
    reference_domain::public_link::numeric_pmid(text).unwrap_or_else(|| trimmed(text))
}

/// Compare DOI values independently of the common resolver and label prefixes.
pub fn doi(text: &str) -> String {
    reference_domain::public_link::bare_doi(&normalized(text)).to_owned()
}

/// Canonical identifiers and retained contradictions for every comparison path.
pub fn identity(work: &reference_domain::Bibliography) -> reference_domain::identity::Identity {
    reference_domain::identity::Identity::of(work, doi, pmid)
}

/// Research candidates share the library merge policy for identifier conflicts.
pub fn duplicates(
    papers: &[reference_domain::Reference],
    vectors: Option<&[Vec<f32>]>,
) -> reference_domain::relations::Candidates {
    reference_domain::relations::duplicates_by(papers, vectors, identity)
}

/// The index separates individual authors with line breaks. Collapse whitespace
/// inside names and queries so a match cannot span two authors.
pub fn author(text: &str) -> String {
    normalized(text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Keep original qualifiers (e.g. "(Electronic)") in the bibliography.
/// Exact identifier comparisons ignore only presentation differences.
pub fn number(text: &str) -> String {
    let token = trimmed(text);
    let value = token
        .strip_prefix("https://orcid.org/")
        .or_else(|| token.strip_prefix("http://orcid.org/"))
        .unwrap_or(&token);
    let digits = value.split_once('(').map_or(value, |(v, _)| v);
    digits
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '-')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizing_a_comparison_key_cannot_change_it() {
        for letter in 'A'..='Z' {
            for mark in '\u{300}'..='\u{36f}' {
                let key = normalized(&format!("{letter}{mark}"));
                assert_eq!(key, normalized(&key), "{letter} + {mark:?}");
            }
        }
        assert_eq!(normalized("J\u{030c}"), normalized("\u{01f0}"));
    }

    #[test]
    fn equivalent_identifiers_share_a_key_without_erasing_leading_zeros() {
        assert_eq!(trimmed(" \u{ff11}23 "), trimmed("123"));
        assert_ne!(trimmed("0123"), trimmed("123"));
        assert_eq!(trimmed("\u{3000}"), "");
        assert_eq!(
            doi(" HTTPS://DX.DOI.ORG/10.1234/AbC "),
            doi("doi:10.1234/abc")
        );
    }
}
