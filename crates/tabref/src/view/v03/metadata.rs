use tabref_core::contract::{Change, Frames, PageModel, Truncation, redact_url};

use super::{body::quantity, tokens::quote_label};

pub(super) const FIND_HINT: &str = "tabref see --find <text>";

pub(crate) fn is_untitled(title: &str, url: &str) -> bool {
    title.is_empty() || url_title(title, url)
}

pub(crate) fn json_title<'a>(title: &'a str, url: &str) -> &'a str {
    if is_untitled(title, url) { "" } else { title }
}

pub(super) fn shown_title(title: &str, url: &str) -> String {
    if is_untitled(title, url) {
        "(untitled)".to_owned()
    } else {
        quote_label(title).text
    }
}

fn without_scheme(url: &str) -> &str {
    match url.split_once("://") {
        Some((scheme, rest))
            if scheme.starts_with(|ch: char| ch.is_ascii_alphabetic())
                && scheme
                    .bytes()
                    .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, b'+' | b'-' | b'.')) =>
        {
            rest
        }
        _ => url,
    }
}

fn url_title(title: &str, url: &str) -> bool {
    let short_url = without_scheme(url);
    let title = without_scheme(title);
    if title == short_url || percent_decoded(title) == percent_decoded(short_url) {
        return true;
    }
    let Some(authority) = short_url
        .strip_suffix('/')
        .filter(|s| !s.is_empty() && !s.contains(['/', '?', '#']))
    else {
        return false;
    };
    let host = authority.rsplit_once(':').and_then(|(host, port)| {
        (!port.is_empty() && port.bytes().all(|ch| ch.is_ascii_digit())).then_some(host)
    });
    title == authority
        || host.is_some_and(|host| title == host || title.strip_suffix('/') == Some(host))
}

pub(super) fn title_urls<'a>(records: &'a [Change], url: &'a str) -> (&'a str, &'a str) {
    records
        .iter()
        .find_map(|record| match record {
            Change::Url { old, new } => Some((old.as_str(), new.as_str())),
            _ => None,
        })
        .unwrap_or((url, url))
}

fn percent_decoded(url: &str) -> String {
    let mut remaining = url.as_bytes();
    let mut decoded = Vec::with_capacity(remaining.len());
    let hex = |byte: u8| (byte as char).to_digit(16).map(|digit| digit as u8);
    while let [first, tail @ ..] = remaining {
        if let [b'%', hi, lo, rest @ ..] = remaining
            && let (Some(hi), Some(lo)) = (hex(*hi), hex(*lo))
        {
            decoded.push(hi * 16 + lo);
            remaining = rest;
        } else {
            decoded.push(*first);
            remaining = tail;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

pub(super) fn header(model: &PageModel) -> String {
    let title = shown_title(&model.title, &model.url);
    format!("page {title} {}", redact_url(&model.url))
        .trim_end()
        .to_owned()
}

pub(super) fn frames_line(frames: &Frames) -> Option<String> {
    let stats = frames.stats;
    let timed_out = frames
        .skipped
        .iter()
        .filter(|frame| frame.out_of_process && frame.reason.is_unread())
        .count();
    let mut parts = Vec::new();
    let moved = timed_out.min(stats.cross_origin);
    let cross = stats.cross_origin - moved;
    let unread = stats.unread + moved;
    for (number, label) in [
        (cross, "cross-origin (ads, widgets)"),
        (stats.tiny, "tiny or hidden"),
        (stats.empty, "empty"),
        (unread, "not read in time"),
    ] {
        if number != 0 {
            parts.push(format!("{number} {label}"));
        }
    }
    (!parts.is_empty()).then(|| {
        format!(
            "frames: {} not shown: {}",
            stats.skipped(),
            parts.join(", ")
        )
    })
}

pub(super) fn truncation_line(truncation: &Truncation) -> Option<String> {
    let nodes: u64 = truncation
        .frames
        .iter()
        .map(|frame| u64::from(frame.nodes_left))
        .sum();
    (nodes > 0).then(|| {
        let digits = nodes.to_string();
        let mut grouped = String::new();
        for (index, digit) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index) % 3 == 0 {
                grouped.push(',');
            }
            grouped.push(digit);
        }
        let noun = if nodes == 1 { "node" } else { "nodes" };
        format!("not read: {grouped} {noun} past the engine budget; {FIND_HINT} reads one part")
    })
}

pub(super) fn size(lines: usize, chars: usize) -> String {
    let chars = if chars < 1_000 {
        quantity(chars, "char")
    } else {
        format!("{:.1}k chars", chars as f64 / 1_000.0)
    };
    format!("{}, {chars}", quantity(lines, "line"))
}

#[cfg(test)]
mod tests {
    use super::{is_untitled, json_title};

    #[test]
    fn empty_and_url_fallback_titles_are_untitled() {
        let url = "https://example.test/?token=se%20cret%E2%9C%93";
        for title in [
            "",
            url,
            "example.test/?token=se%20cret%E2%9C%93",
            "https://example.test/?token=se cret✓",
            "example.test/?token=se cret✓",
        ] {
            assert!(is_untitled(title, url), "{title}");
        }
        assert!(!is_untitled("Help for https://example.test/", url));
    }

    #[test]
    fn json_empties_raw_and_decoded_url_fallback_titles() {
        let url = "https://example.test/?token=se%20cret%E2%9C%93";
        let decoded = "https://example.test/?token=se cret✓";
        assert_eq!(json_title(url, url), "");
        assert_eq!(json_title(decoded, url), "");
        assert_eq!(json_title("example.test/?token=se cret✓", url), "");
    }

    #[test]
    fn leaves_a_real_title_that_contains_a_url_alone() {
        let url = "https://example.test/?token=se%20cret";
        let title = "Help for https://example.test/?token=se cret";
        assert_eq!(json_title(title, url), title);
    }

    #[test]
    fn chrome_root_titles_match_with_or_without_port() {
        for (title, url) in [
            ("127.0.0.1:8123", "http://127.0.0.1:8123/"),
            ("127.0.0.1", "http://127.0.0.1:8123/"),
            ("example.test", "https://example.test/"),
            ("[::1]:8123", "http://[::1]:8123/"),
        ] {
            assert!(is_untitled(title, url), "{title} / {url}");
        }
        assert!(!is_untitled(
            "example.test/path",
            "https://example.test/path/"
        ));
        assert!(!is_untitled("example.test", "https://example.test/?x=/"));
    }

    #[test]
    fn chrome_titles_match_when_only_some_escapes_are_decoded() {
        let url = "http://127.0.0.1:8123/e.html?token=se%20cret%E2%9C%93&x=a%2Fb";
        for title in [
            "127.0.0.1:8123/e.html?token=se cret✓&x=a%2Fb",
            "http://127.0.0.1:8123/e.html?token=se cret✓&x=a%2fb",
        ] {
            assert!(is_untitled(title, url), "{title}");
            assert_eq!(json_title(title, url), "");
        }
    }
}
