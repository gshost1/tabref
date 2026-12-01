use super::action_tests::{engine_with_id, ready, start_watch};
use super::binding_tests::identity;
use crate::CdpConnection;
use crate::act::act_fixture::{deadline, proven, resolved, session};
use serde_json::json;
use tabref_cdp::ScriptedTransport;
use tabref_core::contract::{ActOptions, Action, Engine, NodeId, RefusalCode, Target};

#[test]
fn select_on_a_non_select_preserves_the_legacy_error() {
    let address = || {
        proven(ScriptedTransport::new())
            .expect("Accessibility.getPartialAXTree", identity("Save", false))
    };
    let tab = session().target_id;
    let target = Target::Id(NodeId(9));
    let action = Action::Select {
        option: "One".into(),
    };
    let mut connection = CdpConnection::new(address().boxed());
    let mut engine = engine_with_id(&mut connection);
    engine
        .identities
        .entry(tab.clone())
        .or_default()
        .insert(NodeId(9), ("button".into(), Some("Save".into())));
    assert_eq!(
        engine
            .resolve(&tab, &target, Some(&action), deadline())
            .unwrap(),
        NodeId(9)
    );

    let transport = resolved(start_watch(ready(address())))
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"value":{"error":"not a select"}}}),
        )
        .expect("Runtime.releaseObject", json!({}));
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    engine
        .identities
        .entry(tab.clone())
        .or_default()
        .insert(NodeId(9), ("button".into(), Some("Save".into())));
    let result = engine
        .act(&tab, target, action, ActOptions::default(), deadline())
        .unwrap_err();
    let legacy = tabref_core::AppError::new(
        tabref_core::ErrorCode::ActionNotSupported,
        "DOM node 9 is not a <select>",
    )
    .with_disposition(tabref_core::DeliverySemantics::not_delivered());
    assert_eq!(result.code, RefusalCode::TargetKind);
    assert_eq!(result.candidates, [NodeId(9)]);
    assert_eq!(
        result.details,
        json!({
            "kind": "target_kind",
            "verb": "select",
            "target_kind": "a button",
            "expected": "a select",
        }),
    );
    assert_eq!(
        serde_json::to_vec(&result.legacy.unwrap()).unwrap(),
        serde_json::to_vec(&legacy).unwrap()
    );
    assert_eq!(
        sent.lock().unwrap().last().unwrap()["method"],
        "Runtime.releaseObject"
    );
}
