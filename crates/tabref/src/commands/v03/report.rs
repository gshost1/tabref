use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tabref_core::{AppError, DeliverySemantics, ErrorCode};

use crate::output::outcome::Outcome;
use crate::view::v03::reply::{ErrorDisplay, ErrorInput, ErrorText, error_json, render_error};

use super::state::State;

#[derive(Deserialize, Serialize)]
pub(super) struct StepReport {
    pub(super) text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) digest: Option<String>,
    data: Value,
}

impl StepReport {
    pub(super) fn plain(text: String) -> Self {
        Self {
            text,
            digest: None,
            data: Value::Null,
        }
    }

    pub(super) fn read(report: &Outcome) -> Result<Self, AppError> {
        Ok(serde_json::from_str(
            report.data["format_03"]
                .as_str()
                .ok_or_else(|| AppError::internal("Missing 0.3 step report"))?,
        )?)
    }
}

#[derive(Deserialize, Serialize)]
struct FailedBatch {
    version: String,
    ok: bool,
    command: String,
    text: String,
    digest: String,
    error: StepError,
}

#[derive(Deserialize, Serialize)]
struct StepError {
    code: String,
    message: String,
    hint: Option<String>,
    details: Value,
}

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
    include_json: bool,
    command: &str,
    text: String,
    digest: Option<&str>,
    data: impl FnOnce() -> Value,
) -> Result<Outcome, AppError> {
    if !include_json {
        return Ok(Outcome::new(text, Value::Null));
    }
    let reply = Success {
        version: "0.3",
        ok: true,
        command,
        text: &text,
        digest,
        data: data(),
    };
    encoded(true, text.clone(), || reply)
}

pub(super) fn encoded<E: Serialize>(
    include_json: bool,
    text: String,
    envelope: impl FnOnce() -> E,
) -> Result<Outcome, AppError> {
    if !include_json {
        return Ok(Outcome::new(text, Value::Null));
    }
    Ok(Outcome::new(
        text,
        json!({"format_03": serde_json::to_string(&envelope())?}),
    ))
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
                hint: if code == "cdp_not_a_browser" {
                    Some(
                        "read and act on the app's page with see and do (js to read it)".to_owned(),
                    )
                } else {
                    error.suggestion.clone()
                },
            },
        )
        .display()
    };
    display.with_engine_details(error.details.clone().unwrap_or_default())
}

pub(super) fn failure(command: &str, error: AppError, state: &State) -> AppError {
    let display = display(&error);
    let notes = state.notes().unwrap_or_default();
    let mut refs = crate::view::v03::RefBook::memory("", 1, Default::default());
    let reply = render_error(&display, &notes, None, &mut refs);
    carry_error(state.include_json, error, &display, &reply.text, || {
        error_json(command, &reply, &display, None, None)
    })
}

pub(super) fn batch_failure(
    state: &State,
    mut error: AppError,
    steps: &[StepReport],
    total: usize,
) -> Result<AppError, AppError> {
    if !is_formatted(&error) {
        error = failure("tabref do", error, state);
    }
    if !state.include_json {
        let failure_text = error
            .details
            .as_ref()
            .and_then(|details| details["text"].as_str())
            .ok_or_else(|| AppError::internal("Missing 0.3 step error"))?
            .to_owned();
        let skipped = total - steps.len() - 1;
        let text = batch_text(steps, &failure_text, skipped);
        if !steps.is_empty()
            && matches!(
                error.disposition,
                DeliverySemantics::NotDelivered | DeliverySemantics::Unknown
            )
        {
            error.disposition = DeliverySemantics::uncertain();
        }
        error.details = Some(json!({ "text": text }));
        return Ok(error);
    }
    let encoded = error
        .details
        .as_ref()
        .and_then(|details| details["format_03"].as_str())
        .ok_or_else(|| AppError::internal("Missing 0.3 step error"))?;
    let mut batch: FailedBatch = serde_json::from_str(encoded)?;
    batch.command = "tabref do".to_owned();
    let skipped = total - steps.len() - 1;
    batch.text = batch_text(steps, &batch.text, skipped);
    let details = &mut batch.error.details;
    if !details.is_object() {
        *details = json!({});
    }
    details["failed_step"] = json!(steps.len() + 1);
    details["steps_done"] = json!(steps.iter().map(|step| &step.data).collect::<Vec<_>>());
    if !steps.is_empty()
        && matches!(
            error.disposition,
            DeliverySemantics::NotDelivered | DeliverySemantics::Unknown
        )
    {
        error.disposition = DeliverySemantics::uncertain();
        details["disposition"] = json!(error.disposition);
    }
    error.details =
        Some(json!({ "format_03": serde_json::to_string(&batch)?, "text": batch.text }));
    Ok(error)
}

fn batch_text(steps: &[StepReport], failure: &str, skipped: usize) -> String {
    let mut lines = steps
        .iter()
        .filter_map(|step| step.text.lines().next())
        .collect::<Vec<_>>();
    lines.push(failure.trim_end_matches('\n'));
    let skipped_line = match skipped {
        0 => None,
        1 => Some("1 step after it did not run".to_owned()),
        count => Some(format!("{count} steps after it did not run")),
    };
    lines.extend(skipped_line.as_deref());
    lines.join("\n")
}

pub(super) fn is_formatted(error: &AppError) -> bool {
    error.details.as_ref().is_some_and(|details| {
        details["format_03"].is_string()
            || details.as_object().is_some_and(|fields| {
                fields.len() == 1 && fields.get("text").is_some_and(serde_json::Value::is_string)
            })
    })
}

pub(super) fn carry_error<E: Serialize>(
    include_json: bool,
    mut error: AppError,
    display: &ErrorDisplay,
    text: &str,
    envelope: impl FnOnce() -> E,
) -> AppError {
    error.message.clone_from(&display.text.message);
    error.suggestion.clone_from(&display.text.hint);
    error.platform_detail = None;
    error.details = None;
    if include_json {
        if let Ok(json) = serde_json::to_string(&envelope()) {
            error.details = Some(serde_json::json!({ "format_03": json, "text": text }));
        }
    } else {
        error.details = Some(serde_json::json!({ "text": text }));
    }
    error
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn batch_text_lists_ran_failed_and_skipped_steps_in_order() {
        let steps = [StepReport {
            text: "ok fill\npage changed: full view".into(),
            digest: None,
            data: Value::Null,
        }];
        assert_eq!(
            batch_text(&steps, "error element_disabled: locked\n", 1),
            "ok fill\nerror element_disabled: locked\n1 step after it did not run"
        );
        assert_eq!(
            batch_text(&steps, "error element_disabled: locked\n", 2),
            "ok fill\nerror element_disabled: locked\n2 steps after it did not run"
        );
    }

    #[test]
    fn success_and_error_wire_envelopes_have_ordered_keys_and_trimmed_text() {
        let outcome = success(
            true,
            "tabref see",
            "view".into(),
            Some("view"),
            || json!({}),
        )
        .unwrap();
        assert_eq!(
            outcome.data["format_03"],
            r#"{"version":"0.3","ok":true,"command":"tabref see","text":"view","digest":"view","data":{}}"#
        );
        let display = ErrorInput::MalformedRef("e01").display();
        let mut refs = crate::view::v03::RefBook::memory("", 1, Default::default());
        let reply = render_error(&display, &[], None, &mut refs);
        let wire =
            serde_json::to_string(&error_json("tabref see e01", &reply, &display, None, None))
                .unwrap();
        assert_eq!(
            wire,
            r#"{"version":"0.3","ok":false,"command":"tabref see e01","text":"error ref_malformed: \"e01\" is not a ref; refs look like e12","digest":"error ref_malformed: \"e01\" is not a ref; refs look like e12","error":{"code":"ref_malformed","message":"\"e01\" is not a ref; refs look like e12","hint":null,"details":null}}"#
        );
    }

    #[test]
    fn text_only_replies_do_not_build_envelopes() {
        let missing = || -> Value { panic!("plain output built a 0.3 envelope") };
        let outcome = success(false, "tabref see", "view".into(), None, missing).unwrap();
        assert_eq!(outcome, Outcome::new("view", Value::Null));

        let display = ErrorInput::MalformedRef("e01").display();
        let error = carry_error(
            false,
            AppError::new(ErrorCode::StaleRef, "gone"),
            &display,
            "error ref_malformed: gone",
            missing,
        );
        assert_eq!(
            error.details,
            Some(json!({"text": "error ref_malformed: gone"}))
        );
    }
}
