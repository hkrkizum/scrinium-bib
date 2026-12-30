//! Common confidentiality checks for newly exported bibliographic links.

/// Flag common credential-bearing URLs without discarding ordinary publisher
/// parameters such as article IDs. This does not determine whether a URL is public.
pub fn has_credentials(value: &str) -> bool {
    if value.split_once("://").is_some_and(|(_, authority)| {
        authority
            .split(['/', '?', '#'])
            .next()
            .is_some_and(|host| host.contains('@'))
    }) {
        return true;
    }
    let Some((_, query)) = value.split_once(['?', '#']) else {
        return false;
    };
    query.split(['&', ';', '#', '?']).any(|pair| {
        let Some((name, _)) = pair.split_once('=') else {
            return false;
        };
        let mut key = String::new();
        let mut bytes = name.bytes();
        while let Some(mut ch) = bytes.next() {
            if ch == b'%' {
                let digit = |byte: u8| char::from(byte).to_digit(16);
                let Some(hi) = bytes.next().and_then(digit) else {
                    return true;
                };
                let Some(lo) = bytes.next().and_then(digit) else {
                    return true;
                };
                ch = (hi * 16 + lo) as u8;
            }
            if ch.is_ascii_alphanumeric() {
                key.push(char::from(ch.to_ascii_lowercase()));
            }
        }
        matches!(
            key.as_str(),
            "auth"
                | "authorization"
                | "apikey"
                | "signature"
                | "sig"
                | "password"
                | "pass"
                | "passwd"
                | "session"
                | "sessionid"
                | "sid"
                | "credential"
                | "jwt"
                | "bearer"
        ) || ["token", "secret", "signature", "credential"]
            .iter()
            .any(|suffix| key.ends_with(suffix))
    })
}

/// Digits in a numeric PubMed accession, preserving source width and leading zeros.
pub fn pmid_digits(value: &str) -> Option<&str> {
    let digits = match value.trim().split_once([':', '\u{ff1a}']) {
        Some((label, rest)) if label.trim().eq_ignore_ascii_case("pmid") => rest.trim(),
        _ => value.trim(),
    };
    (!digits.is_empty()
        && digits
            .chars()
            .all(|c| c.is_ascii_digit() || ('\u{ff10}'..='\u{ff19}').contains(&c)))
    .then_some(digits)
}

/// Use ASCII digits for exact lookup and output. Never interpret other accession types.
pub fn numeric_pmid(value: &str) -> Option<String> {
    pmid_digits(value)?
        .chars()
        .map(|digit| {
            if digit.is_ascii_digit() {
                Some(digit)
            } else {
                char::from_u32(u32::from(digit) - 0xff10 + u32::from('0'))
            }
        })
        .collect()
}

/// Extract only the path of a recognized HTTP DOI resolver, preserving escaped separators.
/// This does not authorize publication. Check credentials on the original first.
pub fn resolver_path(value: &str) -> Option<&str> {
    let (scheme, rest) = value.trim().split_once("://")?;
    if !scheme.eq_ignore_ascii_case("https") && !scheme.eq_ignore_ascii_case("http") {
        return None;
    }
    let (authority, path) = rest.split_once('/')?;
    let host = if let Some((host, port)) = authority.split_once(':') {
        port.parse::<u16>().ok()?;
        host
    } else {
        authority
    };
    if host.ends_with("..") || !is_doi_resolver(host) {
        return None;
    }
    path.split(['?', '#']).next()
}

/// Extract a DOI while keeping question marks and hashes in bare values.
pub fn bare_doi(value: &str) -> &str {
    let value = value.trim();
    if value
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("doi:"))
    {
        return value[4..].trim();
    }
    resolver_path(value).unwrap_or(value)
}

/// Whether a parsed HTTP host belongs to the DOI resolver.
pub fn is_doi_resolver(host: &str) -> bool {
    let host = host.trim_end_matches('.');
    host.eq_ignore_ascii_case("doi.org") || host.eq_ignore_ascii_case("dx.doi.org")
}

/// Compare the resolver path with an explicit DOI, independently of whether
/// an output format can safely carry the original URL or its parameters.
pub fn resolver_conflicts(explicit: Option<&str>, path: &str) -> bool {
    let id = path
        .split(['?', '#'])
        .next()
        .unwrap_or_default()
        .trim_start_matches('/');
    explicit.is_some_and(|doi| !id.eq_ignore_ascii_case(bare_doi(doi)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolver_boundaries_preserve_opaque_suffixes_and_reject_lookalikes() {
        assert_eq!(
            bare_doi("https://doi.org.:443/10.1111/a%3Fb?source=journal#p1"),
            "10.1111/a%3Fb"
        );
        assert_eq!(bare_doi("doi:10.1111/a?b#c"), "10.1111/a?b#c");
        for input in [
            "https://doi.org.evil/10.1111/a?b",
            "https://user@doi.org/10.1111/a",
            "https://doi.org:abc/10.1111/a",
            "https://doi.org../10.1111/a",
            "file://doi.org/10.1111/a",
        ] {
            assert_eq!(bare_doi(input), input);
        }
        assert_eq!(numeric_pmid("PMID: \u{ff10}123").as_deref(), Some("0123"));
        for input in ["PMC123", "WOS:123", "PMID:", "123-4", "PMID: -1"] {
            assert_eq!(numeric_pmid(input), None);
        }
    }
}
