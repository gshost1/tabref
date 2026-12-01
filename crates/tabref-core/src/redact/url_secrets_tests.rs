use std::time::{Duration, Instant};

use super::{
    REDACTED, SECRET_KEY_SUFFIXES, SECRET_QUERY_KEYS, redact_url, secret_key, shown_title,
};

fn shown(url: &str) -> String {
    redact_url(url).into_owned()
}

#[test]
fn every_listed_key_has_its_value_redacted() {
    for key in SECRET_QUERY_KEYS {
        assert_eq!(
            shown(&format!("https://a.test/p?{key}=s3cr3t&x=1")),
            format!("https://a.test/p?{key}={REDACTED}&x=1")
        );
    }
}

#[test]
fn additional_credential_keys_match_across_spellings() {
    for (plain, mixed, hyphenated, underscored) in [
        ("ticket", "TiCkEt", "tic-ket", "tic_ket"),
        ("sessionid", "SessionID", "session-id", "session_id"),
        ("pass", "PaSs", "pa-ss", "pa_ss"),
        ("pwd", "PwD", "p-wd", "p_wd"),
        ("otp", "OtP", "o-tp", "o_tp"),
        (
            "client_assertion",
            "Client_Assertion",
            "client-assertion",
            "clientassertion",
        ),
        (
            "SAMLResponse",
            "sAmLrEsPoNsE",
            "SAML-Response",
            "SAML_Response",
        ),
    ] {
        for key in [plain, mixed, hyphenated, underscored] {
            for spelling in [key.to_owned(), format!("outer[{key}]")] {
                assert_eq!(
                    shown(&format!("https://a.test/?{spelling}=v")),
                    format!("https://a.test/?{spelling}=REDACTED")
                );
            }
        }
    }
}

#[test]
fn redacting_a_two_megabyte_query_stays_under_the_budget() {
    let pair = "filter[sort]=date&";
    let query = pair.repeat(2_000_000 / pair.len());
    let url = format!("https://a.test/?{query}token=synthetic");
    let started = Instant::now();
    let redacted = redact_url(&url);
    let elapsed = started.elapsed();
    assert_eq!(redacted, format!("https://a.test/?{query}token=REDACTED"));
    let budget = Duration::from_millis(if cfg!(debug_assertions) { 2_000 } else { 200 });
    assert!(elapsed < budget, "{elapsed:?} exceeded {budget:?}");
}

#[test]
fn compound_and_legacy_credential_keys_are_secret_in_queries_and_fragments() {
    for key in [
        "authcode",
        "auth_code",
        "privatekey",
        "sessionkey",
        "x-api-key",
        "passwd",
        "passphrase",
        "phpsessid",
    ] {
        assert_eq!(
            shown(&format!("https://a.test/?{key}=value")),
            format!("https://a.test/?{key}=REDACTED")
        );
        assert_eq!(
            shown(&format!("https://a.test/#{key}=value")),
            "https://a.test/"
        );
    }
}

#[test]
fn similar_non_secret_keys_stay_raw() {
    for key in [
        "passenger",
        "bypass",
        "compass",
        "ticketId",
        "ticket_id",
        "service_ticket",
        "otpauth",
        "totp",
    ] {
        let url = format!("https://a.test/?{key}=value#{key}=value");
        let redacted = redact_url(&url);
        assert!(matches!(redacted, std::borrow::Cow::Borrowed(_)), "{key}");
        assert_eq!(redacted, url);
    }
}

#[test]
fn every_suffix_makes_a_key_secret() {
    for suffix in SECRET_KEY_SUFFIXES {
        for key in [
            format!("my_{suffix}"),
            format!("new-{suffix}"),
            format!("x{suffix}"),
        ] {
            assert!(secret_key(&key), "{key}");
        }
    }
    for key in [
        "csrf_token",
        "pageToken",
        "nextPageToken",
        "webhookSecret",
        "X-Goog-Signature",
        "new_password",
    ] {
        assert!(secret_key(key), "{key}");
    }
}

#[test]
fn keys_are_normalised_before_matching() {
    for key in [
        "TOKEN",
        "Api_Key",
        "API-KEY",
        "apiKey",
        "apikey",
        "accessToken",
        "access-token",
        "AuthToken",
        "tokenHash",
        "oobCode",
        "X-Amz-Signature",
        "x_amz_security_token",
        "Client_SECRET",
        "SID",
        "jwt",
    ] {
        assert!(secret_key(key), "{key}");
        assert_eq!(
            shown(&format!("https://a.test/?{key}=v")),
            format!("https://a.test/?{key}=REDACTED")
        );
    }
}

#[test]
fn percent_escapes_in_a_key_are_decoded_before_matching() {
    assert_eq!(
        shown("https://a.test/?t%6Fken=a&%54oKeN=b&api%5fkey=c&API%5FKEY=d&%70%61%73%73word=e"),
        "https://a.test/?t%6Fken=REDACTED&%54oKeN=REDACTED&api%5fkey=REDACTED&API%5FKEY=REDACTED&%70%61%73%73word=REDACTED"
    );
    assert_eq!(
        shown("https://a.test/?tok%zzen=a"),
        "https://a.test/?tok%zzen=a"
    );
    assert_eq!(
        shown("https://a.test/?token%=a"),
        "https://a.test/?token%=a"
    );
}

#[test]
fn array_style_keys_match_on_any_part() {
    assert_eq!(
        shown(
            "https://a.test/?token[]=a&token%5B%5D=b&auth[token]=c&user[password]=d&user[name]=e"
        ),
        "https://a.test/?token[]=REDACTED&token%5B%5D=REDACTED&auth[token]=REDACTED&user[password]=REDACTED&user[name]=e"
    );
    assert_eq!(
        shown("https://a.test/?filter[sort]=date&items[]=1"),
        "https://a.test/?filter[sort]=date&items[]=1"
    );
}

#[test]
fn every_repeat_of_a_key_is_redacted() {
    assert_eq!(
        shown("https://a.test/?code=1&x=2&code=3&code=4"),
        "https://a.test/?code=REDACTED&x=2&code=REDACTED&code=REDACTED"
    );
}

#[test]
fn a_value_holding_an_equals_sign_is_redacted_whole() {
    assert_eq!(
        shown("https://a.test/?sig=a=b==&x=1"),
        "https://a.test/?sig=REDACTED&x=1"
    );
}

#[test]
fn keys_without_values_and_empty_pairs_stay() {
    assert_eq!(
        shown("https://a.test/?token&x=1"),
        "https://a.test/?token&x=1"
    );
    assert_eq!(
        shown("https://a.test/?key=&bare&&"),
        "https://a.test/?key=REDACTED&bare&&"
    );
    assert_eq!(shown("https://a.test/?"), "https://a.test/?");
}

#[test]
fn other_keys_and_addresses_stay_byte_identical() {
    for url in [
        "https://a.test/",
        "https://a.test/path/to%20x?q=rust+lang&tokenize=1&tokens=2&keys=3&page=2&codec=4&keyboard=5&session_state=6",
        "https://a.test/?x=%E2%9C%93&sort=-date#section-2",
        "https://a.test/doc#/route?page=2",
        "https://a.test/p/@user?tab=1",
        "about:blank",
        "data:text/html,<p>token=1</p>",
        "/admin/products?saved=1",
    ] {
        assert!(
            matches!(redact_url(url), std::borrow::Cow::Borrowed(_)),
            "{url}"
        );
    }
}

#[test]
fn a_fragment_holding_a_secret_is_dropped() {
    for (url, expected) in [
        (
            "https://a.test/cb#access_token=abc&state=1",
            "https://a.test/cb",
        ),
        (
            "https://a.test/cb?x=1#state=1&id_token=abc",
            "https://a.test/cb?x=1",
        ),
        ("https://a.test/cb#Token=abc", "https://a.test/cb"),
        (
            "https://a.test/cb#access%5Ftoken%3Dabc",
            "https://a.test/cb",
        ),
        (
            "https://a.test/cb?code=x#token=abc",
            "https://a.test/cb?code=REDACTED",
        ),
        ("https://a.test/cb#code=abc&state=1", "https://a.test/cb"),
        ("https://a.test/#/cb?code=abc", "https://a.test/"),
        ("https://a.test/#/reset?key=abc", "https://a.test/"),
        ("https://a.test/#/view?apiKey=abc", "https://a.test/"),
        (
            "https://a.test/#state=1&client-secret=abc",
            "https://a.test/",
        ),
        ("https://a.test/#/x;sid=abc", "https://a.test/"),
    ] {
        assert_eq!(shown(url), expected, "{url}");
    }
}

#[test]
fn any_other_fragment_is_kept() {
    assert_eq!(
        shown("https://a.test/doc?token=s#install"),
        "https://a.test/doc?token=REDACTED#install"
    );
    assert_eq!(
        shown("https://a.test/doc#token"),
        "https://a.test/doc#token"
    );
    assert_eq!(
        shown("https://a.test/doc#/route?page=2"),
        "https://a.test/doc#/route?page=2"
    );
    for url in [
        "https://a.test/#barcode=123",
        "https://a.test/#monkey=capuchin",
        "https://a.test/#/search?zipcode=12345",
    ] {
        assert!(matches!(redact_url(url), std::borrow::Cow::Borrowed(_)));
    }
}

#[test]
fn a_secret_fragment_key_can_follow_punctuation_or_another_equals_sign() {
    for fragment in [
        "!code=abc",
        "state:code=abc",
        "a,code=abc",
        "a=b|code=x",
        "a=1 token=abc",
        "a+code=x",
        "\"code=x\"",
        "x==token=y",
        "=token=x",
        "a%7Couter%5Bcode%5D%3Dx",
    ] {
        assert_eq!(
            shown(&format!("https://a.test/#{fragment}")),
            "https://a.test/",
            "{fragment}"
        );
    }
}

#[test]
fn userinfo_is_redacted() {
    assert_eq!(
        shown("http://user:pa55@a.test/p?x=1"),
        "http://REDACTED@a.test/p?x=1"
    );
    assert_eq!(
        shown("https://ghp_abc@github.com/o/r"),
        "https://REDACTED@github.com/o/r"
    );
    assert_eq!(shown("https://u:p@a.test"), "https://REDACTED@a.test");
    assert_eq!(shown("https://a.test/p/@user"), "https://a.test/p/@user");
}

#[test]
fn a_title_that_is_the_address_is_redacted_like_it() {
    let url = "http://127.0.0.1:8000/p?token=s3cr3t&x=1";
    assert_eq!(
        shown_title(url, url),
        "http://127.0.0.1:8000/p?token=REDACTED&x=1"
    );
    assert_eq!(
        shown_title("127.0.0.1:8000/p?token=s3cr3t&x=1", url),
        "127.0.0.1:8000/p?token=REDACTED&x=1"
    );
    assert_eq!(shown_title("Sign in", url), "Sign in");
    assert_eq!(shown_title("", url), "");
}

#[test]
fn a_title_chrome_unescaped_is_still_the_address() {
    let url = "http://127.0.0.1:8000/a%20b/p?token=a%20b%2FS3CR3T&x=%C3%A9";
    assert_eq!(
        shown_title("127.0.0.1:8000/a b/p?token=a b%2FS3CR3T&x=é", url),
        "127.0.0.1:8000/a b/p?token=REDACTED&x=é"
    );
    let caf = "https://a.test/caf%C3%A9?code=S3CR3T";
    assert_eq!(
        shown_title("a.test/café?code=S3CR3T", caf),
        "a.test/café?code=REDACTED"
    );
}

#[test]
fn a_title_without_the_userinfo_or_trailing_slash_is_the_address() {
    let url = "http://user:pw@a.test/?token=S3CR3T";
    assert_eq!(
        shown_title("a.test/?token=S3CR3T", url),
        "a.test/?token=REDACTED"
    );
    let bare = "https://a.test/?sig=S3CR3T";
    assert_eq!(
        shown_title("a.test?sig=S3CR3T", bare),
        "a.test?sig=REDACTED"
    );
}

#[test]
fn a_title_is_kept_even_when_it_looks_like_a_query() {
    let url = "https://a.test/p";
    assert_eq!(shown_title("Docs ?token=x", url), "Docs ?token=x");
}

#[test]
fn a_host_prefixed_title_needs_an_address_boundary_to_be_redacted() {
    let title = "a.test — Home #1 key=foo";
    assert_eq!(shown_title(title, "https://a.test/"), title);
    assert_eq!(shown_title(title, "https://a.test/?key=foo"), title);
    assert_eq!(
        shown_title("a.test/?key=foo", "https://a.test/?key=foo"),
        "a.test/?key=REDACTED"
    );
    assert_eq!(
        shown_title("a.test/?token=x", "https://a.test/"),
        "a.test/?token=REDACTED"
    );
    assert_eq!(
        shown_title("https://a.test/old?token=x", "https://a.test/new"),
        "https://a.test/old?token=REDACTED"
    );
    for title in ["a.test/old?view=list", "a.testing — Home #1 key=foo"] {
        assert!(
            matches!(shown_title(title, "https://a.test/new"), std::borrow::Cow::Borrowed(value) if value == title)
        );
    }
}
