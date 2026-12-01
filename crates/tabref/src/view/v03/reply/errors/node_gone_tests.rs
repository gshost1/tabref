#![allow(clippy::unwrap_used)]

use std::collections::HashMap;

use super::*;

#[test]
fn locator_node_gone_keeps_the_input_refusal_message() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../tests/golden/0.3/reply/a11-stale-fresh.json"
    ))
    .unwrap();
    let model: PageModel = serde_json::from_value(fixture["look"]["model"].clone()).unwrap();
    let target: Control =
        serde_json::from_value(fixture["before"]["body"]["items"][0]["control"].clone()).unwrap();
    let refs = HashMap::from([(target.id, 12)]);
    let mut refs = RefBook::memory(&model.tab, 13, HashMap::from([(model.tab.clone(), refs)]));
    let refusal = Refusal {
        code: RefusalCode::CdpNodeGone,
        details: Value::Null,
        candidates: Vec::new(),
        legacy: None,
    };
    let mut context = RefusalContext {
        model: &model,
        target: Some(&target),
        refs: &mut refs,
        fallback: None,
    };
    let display = display_target_refusal(&refusal, &mut context, false).unwrap();
    assert_eq!(display.code, "cdp_node_gone");
    assert_eq!(
        display.text.message,
        "[e12 button Save] left the page before input was sent"
    );
    assert!(display.text.hint.is_none());
    assert!(display.show_update);
}
