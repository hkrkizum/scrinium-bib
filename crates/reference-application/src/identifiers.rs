//! Stable comparison keys for lookup, duplicate review and publication.
//! Preserve the original spelling and significant leading zeros in the record.

use unicode_normalization::UnicodeNormalization;

/// Normalize compatibility forms and letter case without folding separators.
pub fn normalized(text: &str) -> String {
    text.nfkc().flat_map(char::to_lowercase).collect()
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

#[cfg(test)]
mod tests {
    use super::*;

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
