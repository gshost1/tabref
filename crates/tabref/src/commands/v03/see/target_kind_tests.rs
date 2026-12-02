#![allow(clippy::unwrap_used)]

use super::*;

#[test]
fn target_kind_uses_see_for_a_resolution_refusal() {
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../tests/golden/0.3/reply/a11-stale-fresh.json"
    ))
    .unwrap();
    let look: Look = serde_json::from_value(fixture["look"].clone()).unwrap();
    let mut refs = RefBook::memory(&look.model.tab, 1, Default::default());
    let refusal = Refusal {
        code: RefusalCode::TargetKind,
        details: json!({"verb": "select", "expected": "a control", "target_kind": "a block"}),
        candidates: Vec::new(),
        legacy: None,
    };
    let error = crate::commands::v03::action::refused(
        &see_refusal(refusal),
        "tabref see",
        None,
        None,
        &look,
        &look,
        &crate::daemon::caller_state::CallerState::default(),
        &mut refs,
        true,
    );
    let details = error.details.unwrap();
    let json: serde_json::Value =
        serde_json::from_str(details["format_03"].as_str().unwrap()).unwrap();
    assert_eq!(
        json["text"],
        "error target_kind: see takes a control, not a block"
    );
    assert_eq!(json["error"]["details"]["verb"], "see");
}
