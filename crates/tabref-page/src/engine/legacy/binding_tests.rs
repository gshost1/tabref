use serde_json::{Value, json};
use tabref_cdp::ScriptedTransport;
use tabref_core::ErrorCode;
use tabref_core::contract::{
    ActOptions, Action, Engine, EngineConfig, Item, Locator, RefusalCode, Target,
};

use super::LegacyEngine;
use crate::CdpConnection;
use crate::act::act_fixture::{deadline, proven, resolved, session, token};
use crate::engine::control_id;
use crate::tree::snapshot_fixture::main_frame_only;

pub(super) fn capture() -> ScriptedTransport {
    capture_after(ScriptedTransport::new())
}

pub(super) fn capture_after(transport: ScriptedTransport) -> ScriptedTransport {
    let dom = json!({
        "strings": ["#document", "BUTTON", "#text", "Go", "MAIN", "block", "visible", "static"],
        "documents": [{
            "frameId": 4,
            "nodes": {
                "parentIndex": [-1, 0, 1], "nodeType": [9, 1, 3],
                "nodeName": [0, 1, 2], "nodeValue": [-1, -1, 3],
                "backendNodeId": [1, 20, 21]
            },
            "layout": {
                "nodeIndex": [1, 2], "bounds": [[0, 0, 80, 20], [0, 0, 25, 20]],
                "styles": [[5, 6, 7], [5, 6, 7]]
            }
        }]
    });
    transport
        .expect("Target.setAutoAttach", json!({}))
        .expect("Page.getFrameTree", main_frame_only())
        .expect("DOMSnapshot.captureSnapshot", dom)
        .expect(
            "Accessibility.getFullAXTree",
            json!({"nodes":[
                {"nodeId":"1","backendDOMNodeId":1,"role":{"value":"RootWebArea"},"childIds":["2"]},
                {"nodeId":"2","backendDOMNodeId":20,"role":{"value":"button"},"name":{"value":"Go"}}
            ]}),
        )
        .expect("Target.setAutoAttach", json!({}))
}

pub(super) fn look_capture() -> ScriptedTransport {
    capture()
        .expect(
            "Page.getLayoutMetrics",
            json!({"cssLayoutViewport":{"clientWidth":800,"clientHeight":600}}),
        )
        .expect(
            "Target.getTargetInfo",
            json!({"targetInfo":{"title":"Test"}}),
        )
}

pub(super) fn identity(name: &str, ignored: bool) -> Value {
    json!({"nodes":[{
        "nodeId":"1", "backendDOMNodeId":9, "ignored":ignored,
        "role":{"type":"role","value":"button"},
        "name":{"type":"computedString","value":name}
    }]})
}

#[test]
fn control_id_matches_look_control() {
    let mut connection = CdpConnection::new(look_capture().boxed());
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    engine.adopt_session(&tab, session());
    let look = engine.look(&tab, None, None, deadline()).unwrap();
    let mut expected = token(20);
    expected.frame_id = "MAIN".into();
    expected.loader_id = "LM".into();
    let mut items: Vec<_> = look.model.body.items.iter().collect();
    let control = loop {
        match items.pop().expect("look should contain a control") {
            Item::Block(block) => items.extend(&block.items),
            Item::Control(control) => break control,
            _ => {}
        }
    };
    assert_eq!(control.name, "Go");
    assert_eq!(control.id, control_id(&expected));
}

fn bound_refusal(transport: ScriptedTransport) -> tabref_core::contract::Refusal {
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    engine.adopt_session(&tab, session());
    engine.bind_snapshot(&tab, vec![(token(9), "button".into(), Some("Save".into()))]);
    assert_eq!(engine.known_tokens(&tab), vec![token(9).to_string()]);
    let refusal = engine
        .act(
            &tab,
            Target::Id(control_id(&token(9))),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(engine.connection.input_sends(), 0);
    assert!(
        sent.lock()
            .unwrap()
            .iter()
            .all(|request| request["sessionId"] == "S")
    );
    refusal
}

#[test]
fn bound_snapshot_refuses_rename_without_relooking_or_sending_input() {
    let refusal = bound_refusal(
        proven(ScriptedTransport::new())
            .expect("Accessibility.getPartialAXTree", identity("Delete", false)),
    );
    assert_eq!(refusal.code, RefusalCode::StaleRef);
    assert_eq!(
        refusal.legacy.unwrap().message,
        "{ref} changed since its snapshot{fresh}"
    );
}

#[test]
fn ref_that_disappears_on_identity_read_gets_fresh_marker() {
    let refusal = bound_refusal(proven(ScriptedTransport::new()).expect_error(
        "Accessibility.getPartialAXTree",
        -32000,
        "No node with given id found",
    ));
    let legacy = refusal.legacy.unwrap();
    assert_eq!(legacy.code, ErrorCode::StaleRef);
    assert_eq!(legacy.kind(), Some("cdp_node_gone"));
    assert_eq!(
        legacy.message,
        "DOM node 9 no longer exists in target T{fresh}"
    );
}

#[test]
fn hidden_ref_gone_on_reresolution_gets_fresh_marker() {
    let transport = proven(ScriptedTransport::new())
        .expect("Accessibility.getPartialAXTree", identity("Hidden", true));
    let transport = resolved(transport)
        .expect("Runtime.callFunctionOn", json!({"result":{"value":{}}}))
        .expect("Runtime.releaseObject", json!({}));
    let refusal = bound_refusal(proven(transport).expect_error(
        "Accessibility.getPartialAXTree",
        -32000,
        "No node with given id found",
    ));
    assert_eq!(
        refusal.legacy.unwrap().message,
        "DOM node 9 no longer exists in target T{fresh}"
    );
}

#[test]
fn waiting_for_visibility_does_not_add_a_fresh_marker() {
    let transport = proven(ScriptedTransport::new())
        .expect("Accessibility.getPartialAXTree", identity("Hidden", true));
    let refusal = bound_refusal(proven(transport).expect_error(
        "DOM.resolveNode",
        -32000,
        "No node with given id found",
    ));
    assert_eq!(
        refusal.legacy.unwrap().message,
        "DOM node 9 no longer exists in target T"
    );
}

#[test]
fn unbound_ref_missing_from_a_fresh_look_matches_snapshot_miss_template() {
    let mut connection = CdpConnection::new(look_capture().boxed());
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    engine.adopt_session(&tab, session());
    let error = engine
        .act(
            &tab,
            Target::Id(control_id(&token(9))),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(error.code, RefusalCode::StaleRef);
    let legacy = error.legacy.unwrap();
    assert_eq!(legacy.code, ErrorCode::StaleRef);
    assert_eq!(legacy.message, "{ref} is not in its snapshot");
    assert_eq!(
        legacy.suggestion.as_deref(),
        Some("Run 'tabref snap' for fresh refs, then retry with the new ref")
    );
    assert_eq!(legacy, tabref_core::AppError::stale_ref("{ref}"));
}

#[test]
fn waits_check_the_real_state_of_a_hidden_bound_ref() {
    use tabref_core::contract::{ElementState, StateWait, WaitFor, WaitOutcome};

    for (state, now) in [
        (ElementState::Visible, "visible"),
        (ElementState::Hidden, "hidden"),
        (ElementState::Gone, "hidden"),
    ] {
        let transport = proven(ScriptedTransport::new())
            .expect("Accessibility.getPartialAXTree", identity("Hidden", true));
        let transport = resolved(transport)
            .expect(
                "Runtime.callFunctionOn",
                json!({"result":{"value":{"held":true,"now":now}}}),
            )
            .expect("Runtime.releaseObject", json!({}));
        let sent = transport.sent_log();
        let mut connection = CdpConnection::new(transport.boxed());
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let tab = session().target_id;
        engine.adopt_session(&tab, session());
        engine.bind_snapshot(&tab, vec![(token(9), "button".into(), Some("Save".into()))]);
        let expected_wire = state.wire();
        let outcome = engine
            .wait(
                &tab,
                WaitFor::Element {
                    target: Target::Id(control_id(&token(9))),
                    state,
                },
                deadline(),
            )
            .unwrap();
        let WaitOutcome::Element(StateWait { held, now: actual }) = outcome else {
            panic!("expected an element wait outcome");
        };
        assert!(held);
        assert_eq!(actual, now);
        let sent = sent.lock().unwrap();
        let call = sent
            .iter()
            .find(|request| request["method"] == "Runtime.callFunctionOn")
            .unwrap();
        assert_eq!(call["params"]["arguments"][0]["value"], expected_wire);
        assert_eq!(call["params"]["awaitPromise"], true);
    }
}

#[test]
fn rooted_look_rejects_renamed_or_replaced_bound_refs_before_capture() {
    let cases = [
        (
            proven(ScriptedTransport::new())
                .expect("Accessibility.getPartialAXTree", identity("Delete", false)),
            "cdp_node_drift",
            "{ref} changed since its snapshot{fresh}",
        ),
        (
            ScriptedTransport::new().expect(
                "Page.getFrameTree",
                json!({"frameTree":{"frame":{"id":"F","loaderId":"NEW"}}}),
            ),
            "cdp_document_replaced",
            "Frame F no longer shows the document DOM node 9 was read from{fresh}",
        ),
    ];
    for (transport, kind, message) in cases {
        let sent = transport.sent_log();
        let mut connection = CdpConnection::new(transport.boxed());
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let tab = session().target_id;
        engine.adopt_session(&tab, session());
        engine.bind_snapshot(&tab, vec![(token(9), "button".into(), Some("Save".into()))]);
        let error = engine
            .look(&tab, Some(control_id(&token(9))), None, deadline())
            .unwrap_err();
        assert_eq!(error.code, ErrorCode::StaleRef);
        assert_eq!(error.kind(), Some(kind));
        assert_eq!(error.message, message);
        assert!(
            !sent
                .lock()
                .unwrap()
                .iter()
                .any(|request| request["method"] == "Target.setAutoAttach")
        );
    }
}

#[test]
fn missing_locator_does_not_get_a_fresh_marker() {
    let mut connection = CdpConnection::new(capture().boxed());
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    engine.adopt_session(&tab, session());
    let error = engine
        .act(
            &tab,
            Target::Locate(Locator {
                name: Some("Absent".into()),
                ..Locator::default()
            }),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(error.code, RefusalCode::LocateNotFound);
    assert!(!error.legacy.unwrap().message.contains("{fresh}"));
}

#[test]
fn adopted_session_reuses_surface_page_enable_and_never_attaches() {
    let transport = ScriptedTransport::new()
        .expect("Page.enable", json!({}))
        .expect("Browser.setDownloadBehavior", json!({}))
        .expect("Network.enable", json!({}));
    let transport = proven(transport)
        .expect("Runtime.evaluate", json!({"result":{"value":{}}}))
        .expect("Target.setDiscoverTargets", json!({}))
        .expect_error(
            "Input.dispatchKeyEvent",
            -32001,
            "Session with given id not found",
        );
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    connection
        .call("Page.enable", json!({}), Some("S"), deadline())
        .unwrap();
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    engine.adopt_session(&tab, session());
    engine
        .act(
            &tab,
            Target::Page,
            Action::Press {
                key: "Tab".into(),
                in_target: false,
            },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    let sent = sent.lock().unwrap();
    assert_eq!(
        sent.iter()
            .filter(|request| request["method"] == "Page.enable")
            .count(),
        1
    );
    assert_eq!(sent.last().unwrap()["sessionId"], "S");
    assert!(!sent.iter().any(|request| matches!(
        request["method"].as_str(),
        Some("Target.attachToTarget" | "Target.detachFromTarget")
    )));
}

#[test]
fn detached_adopted_session_is_not_replaced_by_a_new_attachment() {
    let transport = ScriptedTransport::new().push_inbound(json!({
        "method": "Target.detachedFromTarget", "params": {"sessionId":"S"}
    }));
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    connection.poll_pending(deadline()).unwrap();
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    engine.adopt_session(&tab, session());
    let error = engine.eval(&tab, "1", deadline()).unwrap_err();
    assert_eq!(error.kind(), Some("cdp_target_gone"));
    assert_eq!(
        error.message,
        "The browser target behind 'Runtime.evaluate' is gone"
    );
    assert_eq!(
        error.platform_detail.as_deref(),
        Some("the browser detached the target's session")
    );
    assert!(sent.lock().unwrap().is_empty());
}
