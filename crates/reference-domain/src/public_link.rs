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
