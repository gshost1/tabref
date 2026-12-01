use std::collections::HashMap;

use serde_json::{Value, json};
use tabref_core::contract::{Control, PageModel, Refusal, RefusalCode};
use tabref_core::{AppError, ErrorCode};

use super::super::super::{error_json, render_error};
use super::super::{RefBook, RefusalContext, display_refusal};

fn reply(code: RefusalCode, message: &str, hint: &str) -> (String, Value) {
    let refusal = Refusal {
        code,
        details: json!({ "message": message, "hint": hint }),
        candidates: Vec::new(),
        legacy: Some(AppError::new(ErrorCode::ActionFailed, message).with_suggestion(hint)),
    };
    let (text, json) = render(&refusal, "Save");
    let serialized = json.to_string();
    assert!(!text.contains('{'));
    for placeholder in ["{fresh}", "{ref}", "{subject}"] {
        assert!(!serialized.contains(placeholder));
    }
    (text, json)
}

fn render(refusal: &Refusal, target_name: &str) -> (String, Value) {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../tests/golden/0.3/reply/a11-stale-fresh.json"
    ))
    .unwrap();
    let model: PageModel = serde_json::from_value(fixture["look"]["model"].clone()).unwrap();
    let mut target: Control =
        serde_json::from_value(fixture["before"]["body"]["items"][0]["control"].clone()).unwrap();
    target.name = target_name.to_owned();
    let refs = HashMap::from([(target.id, 12), (model.ref_order[0].id, 40)]);
    let mut refs = RefBook::memory(&model.tab, 41, HashMap::from([(model.tab.clone(), refs)]));
    let display = display_refusal(
        refusal,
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

#[test]
fn subject_expansion_preserves_literal_placeholders_in_control_names() {
    let template = "{subject} ({ref}) cannot take focus{fresh}";
    let refusal = Refusal {
        code: RefusalCode::CdpNotFocusable,
        details: json!({ "message": template }),
        candidates: Vec::new(),
        legacy: Some(AppError::new(ErrorCode::ActionFailed, template)),
    };
    for (name, expected) in [
        (
            "a {ref} b",
            "[e12 button a {ref} b] (e12) cannot take focus",
        ),
        (
            "a {fresh} b",
            "[e12 button a {fresh} b] (e12) cannot take focus",
        ),
    ] {
        let (text, json) = render(&refusal, name);
        assert_eq!(text, format!("error cdp_not_focusable: {expected}\n"));
        assert_eq!(json["error"]["message"], expected);
        assert_eq!(json["error"]["details"]["message"], expected);
    }
}

#[test]
fn stale_ref_does_not_require_a_legacy_fresh_marker() {
    let refusal = Refusal {
        code: RefusalCode::StaleRef,
        details: Value::Null,
        candidates: Vec::new(),
        legacy: Some(AppError::stale_ref("{ref}")),
    };
    let (text, json) = render(&refusal, "Save");
    assert_eq!(
        text,
        "error stale_ref: e12 is gone (was [e12 button Save])\nhint: fresh: [e40 button Save]\n"
    );
    assert_eq!(json["error"]["hint"], "fresh: [e40 button Save]");
}
