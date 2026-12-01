/// What tabref prints in place of a hidden value. Its length is fixed, so
/// it does not tell the length of the value either.
pub const HIDDEN_VALUE: &str = "••••••••";

pub const SECRET_QUERY_KEYS: &[&str] = &[
    "token",
    "access_token",
    "refresh_token",
    "id_token",
    "code",
    "password",
    "key",
    "api_key",
    "client_secret",
    "secret",
    "sig",
    "auth",
    "session",
];

pub fn redact_url(url: &str) -> String {
    let url = url.split_once('#').map_or(url, |(before, _)| before);
    let Some((base, query)) = url.split_once('?') else {
        return url.to_owned();
    };
    let mut redacted = String::with_capacity(url.len());
    redacted.push_str(base);
    for (index, pair) in query.split('&').enumerate() {
        redacted.push(if index == 0 { '?' } else { '&' });
        if let Some((key, _)) = pair.split_once('=')
            && SECRET_QUERY_KEYS
                .iter()
                .any(|secret| query_key_matches(key, secret))
        {
            redacted.push_str(key);
            redacted.push_str("=REDACTED");
        } else {
            redacted.push_str(pair);
        }
    }
    redacted
}

fn query_key_matches(key: &str, secret: &str) -> bool {
    let mut key = key.as_bytes().iter().copied();
    for expected in secret.bytes() {
        let Some(byte) = key.next() else {
            return false;
        };
        let actual = if byte == b'%' {
            let Some(hi) = key.next().and_then(hex_digit) else {
                return false;
            };
            let Some(lo) = key.next().and_then(hex_digit) else {
                return false;
            };
            hi * 16 + lo
        } else {
            byte
        };
        if !actual.eq_ignore_ascii_case(&expected) {
            return false;
        }
    }
    key.next().is_none()
}

fn hex_digit(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|digit| digit as u8)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_fragments_and_redacts_only_matching_values() {
        assert_eq!(
            redact_url(
                "https://example.test/?Token=one&token=two&x=foo%23bar&tokenize=ok&API%5fKEY=a=b#fragment"
            ),
            "https://example.test/?Token=REDACTED&token=REDACTED&x=foo%23bar&tokenize=ok&API%5fKEY=REDACTED"
        );
        assert_eq!(redact_url("/page#secret?key=value"), "/page");
        assert_eq!(redact_url("/page?key=&bare&&"), "/page?key=REDACTED&bare&&");
        assert_eq!(redact_url("/page"), "/page");
    }

    #[test]
    fn all_closed_list_keys_are_redacted() {
        for key in SECRET_QUERY_KEYS {
            assert_eq!(
                redact_url(&format!("/?{key}=value")),
                format!("/?{key}=REDACTED")
            );
        }
    }
}
