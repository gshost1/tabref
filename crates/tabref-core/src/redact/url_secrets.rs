//! Addresses as output shows them: the value of a query key that carries a
//! secret becomes `REDACTED`, as does any `user:password@` part, and a
//! fragment holding a secret is left out. Everything else in the address
//! stays byte for byte.

use std::borrow::Cow;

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
];

/// A key that ends in one of these, normalised as for
/// [`SECRET_QUERY_KEYS`], is secret too: `csrf_token`, `webhookSecret`,
/// `X-Goog-Signature`, `new_password`.
pub const SECRET_KEY_SUFFIXES: &[&str] = &["token", "secret", "signature", "password"];

/// What a secret value is printed as.
pub const REDACTED: &str = "REDACTED";

/// A fragment holding any of these, after decoding and without regard to
/// case, is dropped whole, as is one with a secret key anywhere in it
/// (`#/reset?key=…`, `#state=1&code=…`).
const FRAGMENT_MARKS: &[&str] = &["token=", "code=", "key="];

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
/// spaces and other characters unescaped; a title that starts with the
/// address up to its query, compared after decoding, is redacted as an
/// address is. Any other title is printed as it is.
pub fn shown_title<'a>(title: &'a str, url: &str) -> Cow<'a, str> {
    let bare = percent_decoded(title.trim());
    let is_address = !bare.is_empty()
        && address_heads(url)
            .iter()
            .any(|head| !head.is_empty() && bare.starts_with(head));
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
            SECRET_QUERY_KEYS
                .iter()
                .any(|secret| normalised(secret.as_bytes()) == part)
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
    let folded = decoded.to_ascii_lowercase();
    FRAGMENT_MARKS.iter().any(|mark| {
        folded
            .windows(mark.len())
            .any(|window| window == mark.as_bytes())
    }) || decoded
        .split(|byte| matches!(byte, b'&' | b'?' | b'#' | b';' | b'/'))
        .filter_map(|pair| {
            let at = pair.iter().position(|byte| *byte == b'=')?;
            Some(&pair[..at])
        })
        .any(secret_name)
}

/// The byte range of `base`'s `user:password@` part, `@` excluded, when it
/// has one: `scheme://` then an authority holding an `@`.
fn userinfo_span(base: &str) -> Option<(usize, usize)> {
    let start = base.find("://")? + 3;
    let authority_end = base[start..]
        .find('/')
        .map_or(base.len(), |offset| start + offset);
    let at = base[start..authority_end].rfind('@')?;
    Some((start, start + at))
}

/// `url` up to its query or fragment as Chrome may show it in a title:
/// whole, without its scheme, without `user:password@`, and without a
/// bare host's trailing `/`; each decoded.
fn address_heads(url: &str) -> Vec<Vec<u8>> {
    let head = url.split(['?', '#']).next().unwrap_or(url);
    let mut forms = vec![head.to_owned()];
    if let Some((_, rest)) = head.split_once("://") {
        forms.push(rest.to_owned());
        if let Some((start, end)) = userinfo_span(head) {
            let plain = format!("{}{}", &head[..start], &head[end + 1..]);
            forms.push(plain[start..].to_owned());
            forms.push(plain);
        }
    }
    let trimmed: Vec<String> = forms
        .iter()
        .filter_map(|form| form.strip_suffix('/').map(str::to_owned))
        .collect();
    forms.extend(trimmed);
    forms.iter().map(|form| percent_decoded(form)).collect()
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
