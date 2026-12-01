//! The page fields output prints, through tabref-core's address
//! redaction: secret query values become `REDACTED`.

pub(crate) use tabref_core::{redact_url, shown_title};

/// The `url` and `title` fields of a page's `--json` data, redacted as
/// they are printed.
pub(crate) fn page_fields(url: &str, title: &str) -> serde_json::Value {
    serde_json::json!({ "url": redact_url(url), "title": shown_title(title, url) })
}
