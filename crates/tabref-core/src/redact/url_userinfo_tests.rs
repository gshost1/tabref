use super::redact_url;

#[test]
fn userinfo_requires_a_leading_scheme_and_authority() {
    for url in [
        "data:text/plain,marker://a@b",
        "mailto:a@b",
        "javascript:'marker://a@b'",
        "blob:https://a@b/id",
        "1https://a@b",
        "ht*tp://a@b",
    ] {
        assert_eq!(redact_url(url), url);
    }
    assert_eq!(
        redact_url("https://user:pass@host"),
        "https://REDACTED@host"
    );
    assert_eq!(
        redact_url("A1+.-://user:pass@host"),
        "A1+.-://REDACTED@host"
    );
}
