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

#[test]
fn retired_ref_shows_identity_without_state_or_value() {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../tests/golden/0.3/reply/a11-stale-fresh.json"
    ))
    .unwrap();
    let model: PageModel = serde_json::from_value(fixture["look"]["model"].clone()).unwrap();
    let mut target: Control =
        serde_json::from_value(fixture["before"]["body"]["items"][0]["control"].clone()).unwrap();
    target.role = "checkbox".to_owned();
    target.states = vec!["focused".to_owned(), "checked".to_owned()];
    target.value = Some("on".to_owned());
    let refs = HashMap::from([(target.id, 12), (model.ref_order[0].id, 40)]);
    let mut refs = RefBook::memory(&model.tab, 41, HashMap::from([(model.tab.clone(), refs)]));
    let mut context = RefusalContext {
        model: &model,
        target: Some(&target),
        refs: &mut refs,
        fallback: None,
    };
    for code in [RefusalCode::StaleRef, RefusalCode::CdpNodeGone] {
        let refusal = Refusal {
            code,
            details: Value::Null,
            candidates: Vec::new(),
            legacy: None,
        };
        let display = display_target_refusal(&refusal, &mut context, true).unwrap();
        assert_eq!(
            display.text.message,
            "e12 is gone (was [e12 checkbox Save])"
        );
        assert_eq!(
            display.text.hint.as_deref(),
            Some("fresh: [e40 button Save]")
        );
    }
}
