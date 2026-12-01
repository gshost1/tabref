use crate::redact::url_secrets;

pub use url_secrets::SECRET_QUERY_KEYS;

/// What tabref prints in place of a hidden value. Its length is fixed, so
/// it does not tell the length of the value either.
pub const HIDDEN_VALUE: &str = "••••••••";

pub fn redact_url(url: &str) -> String {
    let url = url.split_once('#').map_or(url, |(before, _)| before);
    url_secrets::redact_url(url).into_owned()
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

    #[test]
    fn shared_matching_redacts_aliases_brackets_and_suffixes() {
        for key in [
            "apikey",
            "access-token",
            "oobCode",
            "token[]",
            "auth[token]",
            "auth%5BToKeN%5D",
            "x-api-key",
            "csrf_token",
            "webhookSecret",
            "X-Goog-Signature",
            "new_password",
        ] {
            assert_eq!(
                redact_url(&format!("/?{key}=value")),
                format!("/?{key}=REDACTED")
            );
        }
    }

    #[test]
    fn redacts_userinfo_and_drops_even_non_secret_fragments() {
        assert_eq!(
            redact_url("https://user:pass@example.test:8443/p@th?sid=123&x=ok#section"),
            "https://REDACTED@example.test:8443/p@th?sid=REDACTED&x=ok"
        );
        assert_eq!(
            redact_url("https://user:pass@example.test#section"),
            "https://REDACTED@example.test"
        );
        assert_eq!(redact_url("/page#"), "/page");
    }

    #[test]
    fn non_secret_url_bytes_except_the_fragment_are_preserved() {
        let url = "https://example.test/p%2f@th?passenger=1&bypass=2&ticketId=3&otpauth=4&&Q=a+b%20c&Q=a=b&bare&";
        assert_eq!(redact_url(url), url);
        assert_eq!(redact_url(&format!("{url}#section")), url);
        assert_eq!(redact_url("/page?"), "/page?");
    }

    #[test]
    fn conservatively_redacts_opaque_url_payloads_without_the_fragment() {
        assert_eq!(
            redact_url("data:text/plain,marker://a@b#section"),
            "data:text/plain,marker://REDACTED@b"
        );
    }
}
