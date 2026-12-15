use std::io::Write;

use tabref_core::{AppError, ErrorPayload, Response};

use super::outcome::Outcome;

/// Prints a successful command: its text on stdout (with any connection
/// warnings separated onto stderr), or the JSON envelope on stdout.
pub(crate) fn emit_ok(command: &str, outcome: Outcome, json: bool) {
    if json {
        let envelope = Response::ok(command, outcome.data);
        let _ = writeln!(std::io::stdout().lock(), "{}", to_json(&envelope));
        return;
    }
    let warnings = warnings_text(Some(&outcome.data));
    if !warnings.is_empty() {
        let _ = write!(std::io::stderr().lock(), "{warnings}");
    }
    if !outcome.text.is_empty() {
        let _ = writeln!(std::io::stdout().lock(), "{}", outcome.text);
    }
}

/// Prints a failed command: the JSON envelope on stdout, or the error as
/// text on stderr.
pub(crate) fn emit_error(command: &str, error: &AppError, json: bool) {
    if json {
        let envelope = Response::err(command, ErrorPayload::from_error(error));
        let _ = writeln!(std::io::stdout().lock(), "{}", to_json(&envelope));
        return;
    }
    let _ = writeln!(std::io::stderr().lock(), "{}", error_text(error));
}

pub(crate) fn error_text(error: &AppError) -> String {
    let mut text = String::new();
    text.push_str(&format!("error {}", error.code.as_str()));
    if let Some(kind) = error.kind() {
        text.push_str(&format!(" ({kind})"));
    }
    text.push_str(": ");
    text.push_str(&error.message);
    if let Some(detail) = &error.platform_detail {
        text.push_str(&format!("\ndetail: {detail}"));
    }
    if let Some(suggestion) = &error.suggestion {
        text.push_str(&format!("\nhint: {suggestion}"));
    }
    for warning in warning_lines(error.details.as_ref()) {
        text.push_str(&format!("\nwarning: {warning}"));
    }
    text
}

pub(crate) fn warnings_text(value: Option<&serde_json::Value>) -> String {
    let mut text = String::new();
    for warning in warning_lines(value) {
        text.push_str(&format!("warning: {warning}\n"));
    }
    text
}

fn warning_lines(value: Option<&serde_json::Value>) -> impl Iterator<Item = &str> {
    value
        .and_then(|details| details.get("warnings"))
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
}

fn to_json(envelope: &Response) -> String {
    serde_json::to_string(envelope).unwrap_or_else(|error| {
        format!(
            r#"{{"version":"{}","ok":false,"command":"{}","error":{{"code":"INTERNAL","message":"{error}"}}}}"#,
            tabref_core::ENVELOPE_VERSION,
            envelope.command
        )
    })
}

#[cfg(test)]
#[path = "emit_tests.rs"]
mod tests;
