use super::{REDACTED, SECRET_QUERY_KEYS, redact_url, shown_title};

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
fn keys_match_without_regard_to_case() {
    assert_eq!(
        shown("https://a.test/?TOKEN=one&Api_Key=two&Client_SECRET=three"),
        "https://a.test/?TOKEN=REDACTED&Api_Key=REDACTED&Client_SECRET=REDACTED"
    );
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
        "https://a.test/path/to%20x?q=rust+lang&tokenize=1&mytoken=2&keys=3&page=2",
        "https://a.test/?x=%E2%9C%93&sort=-date#section-2",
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
fn an_oauth_token_fragment_is_dropped() {
    assert_eq!(
        shown("https://a.test/cb#access_token=abc&state=1"),
        "https://a.test/cb"
    );
    assert_eq!(
        shown("https://a.test/cb?x=1#state=1&id_token=abc"),
        "https://a.test/cb?x=1"
    );
    assert_eq!(shown("https://a.test/cb#Token=abc"), "https://a.test/cb");
    assert_eq!(
        shown("https://a.test/cb#access%5Ftoken%3Dabc"),
        "https://a.test/cb"
    );
    assert_eq!(
        shown("https://a.test/cb?code=x#token=abc"),
        "https://a.test/cb?code=REDACTED"
    );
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
}

#[test]
fn a_question_mark_in_the_fragment_is_not_a_query() {
    assert_eq!(
        shown("https://a.test/#/view?key=1"),
        "https://a.test/#/view?key=1"
    );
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
fn a_title_is_kept_even_when_it_looks_like_a_query() {
    let url = "https://a.test/p";
    assert_eq!(shown_title("Docs ?token=x", url), "Docs ?token=x");
}
