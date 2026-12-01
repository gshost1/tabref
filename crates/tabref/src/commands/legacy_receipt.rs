use std::collections::HashSet;

use serde_json::{Value, json};
use tabref_core::AppError;
use tabref_core::contract::legacy::{LegacyLate, LegacyReadback, LegacyReport, LegacyScrollHead};
use tabref_page::DownloadRecord;

use super::focus::focus_receipt;
use crate::session::action_effects::ActionEffects;

#[derive(Clone, Copy)]
pub(super) struct RefWords<'a> {
    pub(super) subject: &'a str,
    pub(super) bare_ref: &'a str,
}

pub(super) fn error_for_target(mut error: AppError, words: Option<RefWords<'_>>) -> AppError {
    let Some(RefWords { subject, bare_ref }) = words else {
        return error;
    };
    error.message = error
        .message
        .split_inclusive('}')
        .fold(String::new(), |mut message, part| {
            if let Some(prefix) = part.strip_suffix("{subject}") {
                message.push_str(prefix);
                message.push_str(subject);
            } else if let Some(prefix) = part.strip_suffix("{ref}") {
                message.push_str(prefix);
                message.push_str(bare_ref);
            } else {
                message.push_str(part);
            }
            message
        });
    error
}

pub(super) struct WatchedReceipt {
    pub(super) effects: ActionEffects,
    pub(super) known: HashSet<String>,
    pub(super) late: Option<LegacyLate>,
}

pub(super) fn watched_receipt(
    mut report: LegacyReport,
    downloads: Vec<DownloadRecord>,
    words: Option<RefWords<'_>>,
) -> Result<WatchedReceipt, AppError> {
    if let Some(error) = report.error.take() {
        return Err(error_for_target(error, words));
    }
    Ok(WatchedReceipt {
        effects: ActionEffects {
            settled: report.settle,
            new_tab: report.new_tab,
            url_before: report.url_before,
            page: report.page,
            downloads,
            ..ActionEffects::default()
        },
        known: report.known.into_iter().collect(),
        late: report.late,
    })
}

pub(super) fn pointer_data(
    report: &LegacyReport,
    verb: &str,
    label: &str,
    count: Option<u32>,
) -> Option<Value> {
    let point = report.point?;
    let mut data = json!({ "action": verb, "target": label, "point": point });
    if let Some(count) = count {
        data["count"] = json!(count);
    }
    Some(data)
}

pub(super) fn checked(report: &LegacyReport, verb: &str, label: &str) -> Option<(String, Value)> {
    let checked = report.checked.as_ref()?;
    let state = match checked.state.as_str() {
        "checked" => true,
        "unchecked" => false,
        _ => return None,
    };
    let summary = if checked.already {
        format!("{label} (already {verb}ed)")
    } else {
        label.to_owned()
    };
    Some((
        summary,
        json!({ "action": verb, "target": label, "checked": state, "changed": !checked.already }),
    ))
}

pub(super) fn focus(
    report: &LegacyReport,
    label: &str,
    launched_by_tabref: bool,
) -> Option<(String, Value)> {
    let Some(LegacyReadback::Focus { kept }) = report.readback else {
        return None;
    };
    Some(focus_receipt(
        label,
        kept,
        !launched_by_tabref && report.focus_background,
    ))
}

pub(super) fn scroll_loop_data(head: &LegacyScrollHead, step: f64, cap: Option<&str>) -> Value {
    let mut data = json!({
        "steps": head.steps,
        "found": head.found,
        "cap": cap,
        "end_confirmed": head.end_confirmed && !head.capped,
        "total_px": step * f64::from(head.steps),
    });
    if !head.found && !head.capped {
        data["stop_reason"] = json!(if head.end_confirmed {
            "end"
        } else {
            "no_growth"
        });
    }
    data
}

#[cfg(test)]
#[path = "legacy_receipt_tests.rs"]
mod tests;
