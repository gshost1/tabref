use serde::Serialize;
use serde_json::Value;
use tabref_core::{AppError, ErrorCode};

use crate::output::outcome::Outcome;
use crate::view::v03::reply::{ErrorDisplay, ErrorInput, ErrorText, Reply, error_json};

#[derive(Serialize)]
struct Success<'a> {
    version: &'static str,
    ok: bool,
    command: &'a str,
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    digest: Option<&'a str>,
    data: Value,
}

pub(super) fn success(
    command: &str,
    text: String,
    digest: Option<&str>,
    data: Value,
) -> Result<Outcome, AppError> {
    let reply = Success {
        version: "0.3",
        ok: true,
        command,
        text: &text,
        digest,
        data,
    };
    encoded(text.clone(), &reply)
}

pub(super) fn encoded(text: String, envelope: &impl Serialize) -> Result<Outcome, AppError> {
    Ok(Outcome::new(text, serde_json::to_value(envelope)?))
}

pub(super) fn error(code: &'static str, kind: ErrorCode, message: String) -> AppError {
    AppError::new(kind, message).with_details(serde_json::json!({ "kind": code }))
}

pub(super) fn display(error: &AppError) -> ErrorDisplay {
    let code = error
        .kind()
        .map_or_else(|| error.code.as_str().to_ascii_lowercase(), str::to_owned);
    let display = if code == "tab_busy" {
        ErrorInput::TabBusy.display()
    } else {
        ErrorInput::Code(
            &code,
            ErrorText {
                message: error.message.clone(),
                hint: error.suggestion.clone(),
            },
        )
        .display()
    };
    display.with_engine_details(error.details.clone().unwrap_or_default())
}

pub(super) fn failure(command: &str, error: AppError) -> AppError {
    let display = display(&error);
    let reply = Reply::text(display.lines(), display.digest(), None);
    let envelope = error_json(command, &reply, &display, None, None);
    carry_error(error, &display, &reply.text, &envelope)
}

pub(super) fn carry_error(
    mut error: AppError,
    display: &ErrorDisplay,
    text: &str,
    envelope: &impl Serialize,
) -> AppError {
    error.message.clone_from(&display.text.message);
    error.suggestion.clone_from(&display.text.hint);
    error.platform_detail = None;
    error.details = None;
    if let Ok(json) = serde_json::to_value(envelope) {
        error.details = Some(serde_json::json!({ "format_03": json, "text": text }));
    }
    error
}
