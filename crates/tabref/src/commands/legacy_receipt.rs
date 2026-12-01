use std::collections::HashSet;

use serde_json::{Value, json};
use tabref_core::contract::legacy::{LegacyLate, LegacyReadback, LegacyReport, LegacyScrollHead};
use tabref_core::{AccessibilityNode, AppError, ErrorCode, Point, RefEntry, RefId};
use tabref_page::DownloadRecord;

use super::{click::click_data, focus::focus_receipt, hover::hover_data};
use crate::session::action_effects::ActionEffects;
use crate::session::ref_target::append_fresh_candidate;

#[derive(Clone, Copy)]
pub(super) struct RefWords<'a> {
    pub(super) subject: &'a str,
    pub(super) ref_id: &'a RefId,
    pub(super) entry: &'a RefEntry,
    pub(super) fresh_tree: Option<&'a AccessibilityNode>,
}

pub(super) fn error_for_target(mut error: AppError, words: Option<RefWords<'_>>) -> AppError {
    let Some(RefWords {
        subject,
        ref_id,
        entry,
        fresh_tree,
    }) = words
    else {
        return error;
    };
    let stale = error.code == ErrorCode::StaleRef && error.message.contains("{ref}");
    let reference = ref_id.to_string();
    error.message = error
        .message
        .split_inclusive('}')
        .fold(String::new(), |mut message, part| {
            if let Some(prefix) = part.strip_suffix("{subject}") {
                message.push_str(prefix);
                message.push_str(subject);
            } else if let Some(prefix) = part.strip_suffix("{ref}") {
                message.push_str(prefix);
                message.push_str(&reference);
            } else {
                message.push_str(part);
            }
            message
        });
    match fresh_tree {
        Some(tree) if stale => append_fresh_candidate(error, ref_id, entry, tree),
        _ => error,
    }
}

pub(super) struct WatchedReceipt {
    pub(super) effects: ActionEffects,
    pub(super) known: HashSet<String>,
    pub(super) late: Option<LegacyLate>,
}

/// Wired commands pass `LegacyReport.late` to `render_late`, not
/// `Session::follow_late`: the receipt's main frame is empty by design.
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

pub(super) fn pointer_data(report: &LegacyReport, verb: &str, label: &str) -> Option<Value> {
    let (x, y) = report.point?;
    let point = Point { x, y };
    match verb {
        "click" => Some(click_data(verb, label, &point, 1)),
        "double-click" => Some(click_data(verb, label, &point, 2)),
        "hover" => Some(hover_data(label, &point)),
        _ => None,
    }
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
        "end_confirmed": head.end_confirmed && cap.is_none(),
        "total_px": step * f64::from(head.steps),
    });
    if !head.found && cap.is_none() {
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
