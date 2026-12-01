use super::action_tests::{engine_with_id, ready, start_watch};
use crate::act::act_fixture::{deadline, proven, resolved, session, token};
use crate::{CdpConnection, engine::legacy::control_id};
use serde_json::json;
use tabref_cdp::ScriptedTransport;
use tabref_core::contract::{ActOptions, Action, Engine, NodeId, RefusalCode, Target};

#[test]
fn select_on_a_non_select_preserves_the_legacy_error() {
    let transport = resolved(start_watch(ready(proven(ScriptedTransport::new()))))
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"value":{"error":"not a select"}}}),
        )
        .expect("Runtime.releaseObject", json!({}));
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    let result = engine
        .act(
            &session().target_id,
            Target::Id(NodeId(9)),
            Action::Select {
                option: "One".into(),
            },
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    let legacy = tabref_core::AppError::new(
        tabref_core::ErrorCode::ActionNotSupported,
        "DOM node 9 is not a <select>",
    )
    .with_disposition(tabref_core::DeliverySemantics::not_delivered());
    assert_eq!(result.code, RefusalCode::TargetKind);
    assert_eq!(result.candidates, [control_id(&token(9))]);
    assert_eq!(
        result.details,
        json!({
            "kind": "target_kind",
            "verb": "select",
            "target_kind": "a control that is not a select",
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
