//! Addresses as output shows them: the value of a query key that carries a
//! secret becomes `REDACTED`, as does any `user:password@` part, and a
//! fragment holding a secret is left out. Everything else in the address
//! stays byte for byte.

use std::borrow::Cow;
use std::sync::LazyLock;

/// Query keys whose values are never printed. A key matches once its
/// percent escapes are decoded, its case folded and its `-` and `_`
/// dropped, so `API-Key`, `api_key` and `apiKey` are all `apikey`. A key
/// written `outer[inner]` or `name[]` matches when any part does.
pub const SECRET_QUERY_KEYS: &[&str] = &[
    "token",
    "access_token",
    "refresh_token",
    "id_token",
    "auth_token",
    "token_hash",
    "code",
    "oob_code",
    "password",
    "key",
    "api_key",
    "client_secret",
    "secret",
    "sig",
    "signature",
    "x-amz-signature",
    "x-amz-security-token",
    "auth",
    "session",
    "sid",
    "jwt",
    "ticket",
    "sessionid",
    "pass",
    "pwd",
    "otp",
    "client_assertion",
    "SAMLResponse",
    "authcode",
    "privatekey",
    "sessionkey",
    "xapikey",
    "passwd",
    "passphrase",
    "phpsessid",
];

static NORMALISED_QUERY_KEYS: LazyLock<Vec<Vec<u8>>> = LazyLock::new(|| {
    SECRET_QUERY_KEYS
        .iter()
        .map(|key| normalised(key.as_bytes()))
        .collect()
});

/// A key that ends in one of these, normalised as for
/// [`SECRET_QUERY_KEYS`], is secret too: `csrf_token`, `webhookSecret`,
/// `X-Goog-Signature`, `new_password`.
pub const SECRET_KEY_SUFFIXES: &[&str] = &["token", "secret", "signature", "password"];

/// What a secret value is printed as.
pub const REDACTED: &str = "REDACTED";

/// `url` with its `user:password@` part and the values of its secret
/// query keys replaced by `REDACTED`, and a fragment holding a secret
/// dropped; `url` itself when none of these applies.
pub fn redact_url(url: &str) -> Cow<'_, str> {
    let (before, fragment) = match url.split_once('#') {
        Some((before, fragment)) => (before, Some(fragment)),
        None => (url, None),
    };
    let keep_fragment = fragment.filter(|fragment| !secret_fragment(fragment));
    let (base, query) = match before.split_once('?') {
        Some((base, query)) => (base, Some(query)),
        None => (before, None),
    };
    let userinfo = userinfo_span(base);
    let secret_query = query.is_some_and(|query| query.split('&').any(secret_pair));
    if userinfo.is_none() && !secret_query && keep_fragment == fragment {
        return Cow::Borrowed(url);
    }
    let mut shown = String::with_capacity(url.len());
    match userinfo {
        Some((start, end)) => {
            shown.push_str(&base[..start]);
            shown.push_str(REDACTED);
            shown.push_str(&base[end..]);
        }
        None => shown.push_str(base),
    }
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
/// with its address, without the scheme or `user:password@` and with
/// spaces and other characters unescaped. A title that starts with a
/// decoded address head, followed by `/`, `?`, `#`, or the end of the
/// title, is redacted as an address. Other titles are printed as they are.
pub fn shown_title<'a>(title: &'a str, url: &str) -> Cow<'a, str> {
    let bare = percent_decoded(title.trim());
    let is_address = address_heads(url).iter().any(|head| {
        !head.is_empty()
            && bare
                .strip_prefix(head.as_slice())
                .is_some_and(|tail| matches!(tail.first(), None | Some(b'/' | b'?' | b'#')))
    });
    if is_address {
        redact_url(title)
    } else {
        Cow::Borrowed(title)
    }
}

/// Whether a key, as it appears in a query, names a secret: see
/// [`SECRET_QUERY_KEYS`] and [`SECRET_KEY_SUFFIXES`].
pub fn secret_key(key: &str) -> bool {
    secret_name(&percent_decoded(key))
}

fn secret_name(decoded: &[u8]) -> bool {
    decoded
        .split(|byte| matches!(byte, b'[' | b']'))
        .map(normalised)
        .filter(|part| !part.is_empty())
        .any(|part| {
            NORMALISED_QUERY_KEYS.contains(&part)
                || SECRET_KEY_SUFFIXES
                    .iter()
                    .any(|suffix| part.ends_with(suffix.as_bytes()))
        })
}

fn normalised(name: &[u8]) -> Vec<u8> {
    name.iter()
        .filter(|byte| !matches!(byte, b'-' | b'_'))
        .map(u8::to_ascii_lowercase)
        .collect()
}

fn secret_pair(pair: &str) -> bool {
    pair.split_once('=').is_some_and(|(key, _)| secret_key(key))
}

fn secret_fragment(fragment: &str) -> bool {
    let decoded = percent_decoded(fragment);
    let mut start = 0;
    for (index, &byte) in decoded.iter().enumerate() {
        if byte == b'=' && start < index && secret_name(&decoded[start..index]) {
            return true;
        }
        if !byte.is_ascii_alphanumeric() && !matches!(byte, b'_' | b'-' | b'[' | b']') {
            start = index + 1;
        }
    }
    false
}

/// The byte range of `base`'s `user:password@` part, `@` excluded, when it
/// has one: `scheme://` then an authority holding an `@`.
fn userinfo_span(base: &str) -> Option<(usize, usize)> {
    let (scheme, _) = base.split_once("://")?;
    let [first, rest @ ..] = scheme.as_bytes() else {
        return None;
    };
    if !first.is_ascii_alphabetic()
        || !rest
            .iter()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'-' | b'.'))
    {
        return None;
    }
    let start = scheme.len() + 3;
    let authority_end = base[start..]
        .find('/')
        .map_or(base.len(), |offset| start + offset);
    let at = base[start..authority_end].rfind('@')?;
    Some((start, start + at))
}

/// The decoded authority of `url`, with and without its scheme and user
/// info, or the address head itself for a URL without an authority.
fn address_heads(url: &str) -> Vec<Vec<u8>> {
    let head = url.split(['?', '#']).next().unwrap_or(url);
    let Some((scheme, rest)) = head.split_once("://") else {
        return vec![percent_decoded(head)];
    };
    let authority = rest.split('/').next().unwrap_or(rest);
    let with_scheme = &head[..scheme.len() + 3 + authority.len()];
    let mut forms = vec![percent_decoded(with_scheme), percent_decoded(authority)];
    if let Some((_, host)) = authority.rsplit_once('@') {
        forms.push(percent_decoded(host));
        forms.push(percent_decoded(&format!("{scheme}://{host}")));
    }
    forms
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

#[cfg(test)]
#[path = "url_userinfo_tests.rs"]
mod userinfo_tests;
