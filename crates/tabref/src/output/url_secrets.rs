//! Addresses as output shows them: the value of a query key that carries a
//! secret becomes `REDACTED`, and a fragment holding an OAuth token is left
//! out. Everything else in the address stays byte for byte.

use std::borrow::Cow;

/// Query keys whose values are never printed, matched without regard to
/// case once percent escapes are decoded.
pub(crate) const SECRET_QUERY_KEYS: &[&str] = &[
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

/// What a secret query value is printed as.
pub(crate) const REDACTED: &str = "REDACTED";

/// A fragment holding any of these, after decoding and without regard to
/// case, is an OAuth implicit-flow answer and is dropped whole.
const FRAGMENT_TOKENS: &[&str] = &["access_token=", "id_token=", "token="];

/// `url` with the values of its secret query keys replaced by `REDACTED`
/// and an OAuth token fragment dropped; `url` itself when neither applies.
pub(crate) fn redact_url(url: &str) -> Cow<'_, str> {
    let (before, fragment) = match url.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (url, None),
    };
    let keep_fragment = fragment.filter(|fragment| !holds_token(fragment));
    let (base, query) = match before.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (before, None),
    };
    let secret_query = query.is_some_and(|query| query.split('&').any(secret_pair));
    if !secret_query && keep_fragment == fragment {
        return Cow::Borrowed(url);
    }
    let mut shown = String::with_capacity(url.len());
    shown.push_str(base);
    if let Some(query) = query {
        for (index, pair) in query.split('&').enumerate() {
            shown.push(if index == 0 { '?' } else { '&' });
            match pair.split_once('=') {
                Some((key, _)) if secret_key(key) => {
                    shown.push_str(key);
                    shown.push('=');
                    shown.push_str(REDACTED);
                }
                _ => shown.push_str(pair),
            }
        }
    }
    if let Some(fragment) = keep_fragment {
        shown.push('#');
        shown.push_str(fragment);
    }
    Cow::Owned(shown)
}

/// The title to print for a page at `url`. Chrome titles an untitled page
/// with its address, with or without the scheme; such a title is redacted
/// as the address is. Any other title is printed as it is.
pub(crate) fn shown_title<'a>(title: &'a str, url: &str) -> Cow<'a, str> {
    let bare = title.trim();
    let is_address = !bare.is_empty()
        && (bare == url || url.split_once("://").is_some_and(|(_, rest)| rest == bare));
    if is_address {
        redact_url(title)
    } else {
        Cow::Borrowed(title)
    }
}

/// The `url` and `title` fields of a page's `--json` data, redacted as
/// they are printed.
pub(crate) fn page_fields(url: &str, title: &str) -> serde_json::Value {
    serde_json::json!({ "url": redact_url(url), "title": shown_title(title, url) })
}

fn secret_pair(pair: &str) -> bool {
    pair.split_once('=').is_some_and(|(key, _)| secret_key(key))
}

fn secret_key(key: &str) -> bool {
    let key = percent_decoded(key);
    SECRET_QUERY_KEYS
        .iter()
        .any(|secret| key.eq_ignore_ascii_case(secret.as_bytes()))
}

fn holds_token(fragment: &str) -> bool {
    let fragment = percent_decoded(fragment).to_ascii_lowercase();
    FRAGMENT_TOKENS.iter().any(|token| {
        fragment
            .windows(token.len())
            .any(|window| window == token.as_bytes())
    })
}

/// `text`'s bytes with each valid `%XX` escape decoded; an escape that is
/// not two hex digits stays as it is.
fn percent_decoded(text: &str) -> Vec<u8> {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        let escaped = (bytes[index] == b'%')
            .then(|| {
                Some((
                    hex_digit(*bytes.get(index + 1)?)?,
                    hex_digit(*bytes.get(index + 2)?)?,
                ))
            })
            .flatten();
        match escaped {
            Some((high, low)) => {
                decoded.push(high * 16 + low);
                index += 3;
            }
            None => {
                decoded.push(bytes[index]);
                index += 1;
            }
        }
    }
    decoded
}

fn hex_digit(byte: u8) -> Option<u8> {
    (byte as char).to_digit(16).map(|digit| digit as u8)
}

#[cfg(test)]
#[path = "url_secrets_tests.rs"]
mod tests;
