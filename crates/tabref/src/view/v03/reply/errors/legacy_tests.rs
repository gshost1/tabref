use std::collections::HashMap;

use serde_json::{Value, json};
use tabref_core::contract::{Control, PageModel, Refusal, RefusalCode};
use tabref_core::{AppError, ErrorCode};

use super::super::super::{error_json, render_error};
use super::super::{RefBook, RefusalContext, display_refusal};

fn reply(code: RefusalCode, message: &str, hint: &str) -> (String, Value) {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../tests/golden/0.3/reply/a11-stale-fresh.json"
    ))
    .unwrap();
    let model: PageModel = serde_json::from_value(fixture["look"]["model"].clone()).unwrap();
    let target: Control =
        serde_json::from_value(fixture["before"]["body"]["items"][0]["control"].clone()).unwrap();
    let refs = HashMap::from([(target.id, 12), (model.ref_order[0].id, 40)]);
    let mut refs = RefBook::memory(&model.tab, 41, HashMap::from([(model.tab.clone(), refs)]));
    let refusal = Refusal {
        code,
        details: json!({ "message": message, "hint": hint }),
        candidates: Vec::new(),
        legacy: Some(AppError::new(ErrorCode::ActionFailed, message).with_suggestion(hint)),
    };
    let display = display_refusal(
        &refusal,
        &mut RefusalContext {
            model: &model,
            target: Some(&target),
            refs: &mut refs,
            fallback: None,
        },
    )
    .unwrap();
    let reply = render_error(&display, &[], None, &mut refs);
    let json = serde_json::to_value(error_json(
        "tabref do click e12",
        &reply,
        &display,
        None,
        Some(&target),
    ))
    .unwrap();
    let serialized = json.to_string();
    assert!(!reply.text.contains('{'));
    for placeholder in ["{fresh}", "{ref}", "{subject}"] {
        assert!(!serialized.contains(placeholder));
    }
    (reply.text, json)
}

#[test]
fn legacy_fresh_marker_is_removed_from_message_and_hint() {
    let (text, json) = reply(
        RefusalCode::CdpNotFocusable,
        "cannot take focus {fresh}",
        "{fresh}",
    );
    assert_eq!(text, "error cdp_not_focusable: cannot take focus\n");
    assert_eq!(json["error"]["details"]["message"], "cannot take focus");
}

#[test]
fn legacy_ref_marker_uses_the_surface_ref_not_a_snapshot_ref() {
    let (text, json) = reply(
        RefusalCode::CdpNotFocusable,
        "{ref} cannot take focus",
        "try {ref} after tabref snap",
    );
    assert_eq!(
        text,
        "error cdp_not_focusable: e12 cannot take focus\nhint: try e12 after tabref see\n"
    );
    assert_eq!(json["error"]["message"], "e12 cannot take focus");
}

#[test]
fn legacy_subject_marker_uses_the_control_token() {
    let (text, json) = reply(
        RefusalCode::CdpNotFocusable,
        "{subject} cannot take focus",
        "try {subject}",
    );
    assert_eq!(
        text,
        "error cdp_not_focusable: [e12 button Save] cannot take focus\nhint: try [e12 button Save]\n"
    );
    assert_eq!(
        json["error"]["message"],
        "[e12 button Save] cannot take focus"
    );
}

#[test]
fn stale_ref_uses_the_surface_stable_key_match_instead_of_legacy_text() {
    let (text, _) = reply(
        RefusalCode::StaleRef,
        "{ref} left the page {fresh}",
        "try {subject}",
    );
    assert_eq!(
        text,
        "error stale_ref: e12 is gone (was [e12 button Save])\nhint: fresh: [e40 button Save]\n"
    );
}
