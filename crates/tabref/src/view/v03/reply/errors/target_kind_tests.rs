#![allow(clippy::unwrap_used)]

use serde_json::json;

use super::super::{error_json, render_error};
use super::*;

#[test]
fn target_kind_uses_the_expected_type_for_do() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../tests/golden/0.3/reply/a11-stale-fresh.json"
    ))
    .unwrap();
    let model: PageModel = serde_json::from_value(fixture["look"]["model"].clone()).unwrap();
    let mut refs = RefBook::memory(&model.tab, 1, Default::default());
    let refusal = Refusal {
        code: RefusalCode::TargetKind,
        details: json!({"verb": "select", "expected": "a select", "target_kind": "a button"}),
        candidates: Vec::new(),
        legacy: None,
    };
    let display = display_target_refusal(
        &refusal,
        &mut RefusalContext {
            model: &model,
            target: None,
            refs: &mut refs,
            fallback: None,
        },
        false,
    )
    .unwrap();
    let reply = render_error(&display, &[], None, &mut refs);
    assert_eq!(
        reply.text,
        "error target_kind: select takes a select, not a button\n"
    );
    let json =
        serde_json::to_value(error_json("tabref do select", &reply, &display, None, None)).unwrap();
    assert_eq!(
        json["error"]["message"],
        "select takes a select, not a button"
    );
    assert_eq!(json["error"]["details"], refusal.details);
}
