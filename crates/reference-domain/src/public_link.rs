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

/// Extract a DOI from a resolver URL or a prefixed identifier.
pub fn bare_doi(value: &str) -> &str {
    let value = value.trim();
    [
        "https://doi.org/",
        "http://doi.org/",
        "https://dx.doi.org/",
        "http://dx.doi.org/",
        "doi:",
    ]
    .iter()
    .find_map(|prefix| {
        value
            .get(..prefix.len())
            .filter(|s| s.eq_ignore_ascii_case(prefix))
            .map(|_| value[prefix.len()..].trim())
    })
    .unwrap_or(value)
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
