use tabref_core::contract::{Frames, PageModel, Truncation, redact_url};

use super::{body::quantity, tokens::quote_label};

pub(super) const FIND_HINT: &str = "tabref see --find <text>";

pub(crate) fn redact_title(title: &str, url: &str) -> String {
    let short_url = url.split_once("://").map_or(url, |(_, rest)| rest);
    if title == url || title == short_url {
        return redact_url(title);
    }
    if url.contains('%') {
        let decoded = percent_decoded(url);
        if title == decoded || title == percent_decoded(short_url) {
            let original = if title == decoded { url } else { short_url };
            return percent_decoded(&redact_url(original));
        }
    }
    title.to_owned()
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
    let title = quote_label(&redact_title(&model.title, &model.url)).text;
    let title = if title == "\"\"" {
        "(untitled)".to_owned()
    } else {
        title
    };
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
    use super::redact_title;

    #[test]
    fn masks_raw_and_decoded_url_fallback_titles() {
        let url = "https://example.test/?token=se%20cret%E2%9C%93";
        let decoded = "https://example.test/?token=se cret✓";
        assert_eq!(
            redact_title(url, url),
            "https://example.test/?token=REDACTED"
        );
        assert_eq!(
            redact_title(decoded, url),
            "https://example.test/?token=REDACTED"
        );
        assert_eq!(
            redact_title("example.test/?token=se cret✓", url),
            "example.test/?token=REDACTED"
        );
    }

    #[test]
    fn leaves_a_real_title_that_contains_a_url_alone() {
        let url = "https://example.test/?token=se%20cret";
        let title = "Help for https://example.test/?token=se cret";
        assert_eq!(redact_title(title, url), title);
    }
}
