use tabref_core::redact_url;

#[test]
fn redacts_userinfo_in_wrapped_and_prefixed_urls() {
    for (prefix, suffix) in [
        ("view-source:", "/"),
        ("blob:", "/id"),
        ("filesystem:", "/temporary/x"),
        ("  ", "/"),
        ("\t", "/"),
        ("\r", "/"),
        ("\n", "/"),
        ("\u{0000}", "/"),
        ("\u{0001}", "/"),
        ("\u{001f}", "/"),
        ("\u{007f}", "/"),
        ("é", "/"),
        ("\u{00a0}", "/"),
        ("/redirect/", "/"),
        ("javascript:location='", "/'"),
        ("data:text/html,<a href=", "/>"),
    ] {
        let url = format!("{prefix}https://u:p@h{suffix}");
        let expected = format!("{prefix}https://REDACTED@h{suffix}");
        assert_eq!(redact_url(&url), expected, "{url:?}");
    }
}

#[test]
fn conservatively_redacts_at_signs_in_opaque_url_payloads() {
    assert_eq!(
        redact_url("data:text/plain,marker://a@b"),
        "data:text/plain,marker://REDACTED@b"
    );
}
