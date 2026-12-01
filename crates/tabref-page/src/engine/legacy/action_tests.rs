use serde_json::json;
use tabref_cdp::ScriptedTransport;
use tabref_core::contract::legacy::LegacyReadback;
use tabref_core::contract::{
    ActOptions, Action, Delivery, Engine, EngineConfig, NodeId, RefusalCode, ScrollTo, Target,
    UncertainCode,
};

use super::LegacyEngine;
use super::resolve::Resolved;
use crate::act::act_fixture::{deadline, laid_out, proven, resolved, session, token};
use crate::{ActionNeed, CdpConnection};

fn start_watch(transport: ScriptedTransport) -> ScriptedTransport {
    transport
        .expect("Page.enable", json!({}))
        .expect("Network.enable", json!({}))
        .expect(
            "Page.getFrameTree",
            json!({"frameTree":{"frame":{"id":"F","loaderId":"L"}}}),
        )
        .expect("Runtime.evaluate", json!({"result":{"value":{}}}))
        .expect("Target.setDiscoverTargets", json!({}))
}

fn ready(transport: ScriptedTransport) -> ScriptedTransport {
    resolved(transport)
        .expect("Runtime.callFunctionOn", json!({"result":{"value":{}}}))
        .expect("Runtime.releaseObject", json!({}))
}

fn focus_ready() -> ScriptedTransport {
    let transport = ready(proven(ScriptedTransport::new()));
    let transport = resolved(transport)
        .expect("Runtime.callFunctionOn", json!({"result":{"value":null}}))
        .expect("Runtime.releaseObject", json!({}));
    resolved(proven(transport).expect("DOM.describeNode", json!({"node":{}})))
        .expect("Runtime.callFunctionOn", json!({"result":{"value":true}}))
        .expect("Runtime.releaseObject", json!({}))
}

fn engine_with_id(connection: &mut CdpConnection) -> LegacyEngine<'_> {
    let mut engine = LegacyEngine::new(connection, EngineConfig::default(), None);
    let tab = session().target_id;
    engine.sessions.insert(tab.clone(), session());
    engine
        .tokens
        .entry(tab)
        .or_default()
        .insert(NodeId(9), token(9));
    engine
}

#[test]
fn focus_document_replacement_after_input_is_uncertain_and_leaves_dialog_buffered() {
    let dialog = json!({"method": "Page.javascriptDialogOpening", "sessionId": "S",
        "params": {"type": "alert", "message": "Focus changed the page"}});
    let transport = proven(start_watch(focus_ready()))
        .expect_with_events("DOM.focus", vec![dialog], json!({}))
        .expect("Page.handleJavaScriptDialog", json!({}))
        .expect("Runtime.releaseObjectGroup", json!({}))
        .expect("Runtime.evaluate", json!({"result":{"type":"undefined"}}))
        .expect(
            "Page.getFrameTree",
            json!({"frameTree":{"frame":{"id":"F","loaderId":"new"}}}),
        );
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    engine.set_launched_by_tabref(true);
    let outcome = engine
        .act(
            &session().target_id,
            Target::Id(NodeId(9)),
            Action::Focus,
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert!(matches!(
        outcome.delivery,
        Delivery::Uncertain {
            code: UncertainCode::CdpDocumentReplaced,
            ..
        }
    ));
    let report = outcome.legacy.unwrap();
    let error = report.error.unwrap();
    assert_eq!(error.kind(), Some("cdp_document_replaced"));
    assert_eq!(
        error.disposition,
        tabref_core::DeliverySemantics::DeliveredUnverified
    );
    assert!(report.settle.dialogs.is_empty());
    let dialogs = crate::drain_dialogs(engine.connection, Some("T"));
    assert_eq!(dialogs[0]["answer"]["accept"], true);
    assert_eq!(dialogs[0]["message"], "Focus changed the page");
}

#[test]
fn page_focus_probe_failure_refuses_before_dispatch_on_an_attached_browser() {
    let transport = focus_ready().expect_error("Runtime.evaluate", -32000, "focus probe failed");
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    let error = engine
        .act(
            &session().target_id,
            Target::Id(NodeId(9)),
            Action::Focus,
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(error.code, RefusalCode::CdpProtocolError);
    assert_eq!(
        error.legacy.unwrap().platform_detail.as_deref(),
        Some("focus probe failed")
    );
}

#[test]
fn focus_reads_its_watch_after_the_new_tab_load_wait() {
    let transport = proven(start_watch(focus_ready()))
        .expect("DOM.focus", json!({}))
        .expect("Runtime.releaseObjectGroup", json!({}))
        .expect("Runtime.evaluate", json!({"result":{"type":"undefined"}}));
    let transport = resolved(transport)
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"objectId":"watch"}}),
        )
        .expect("Runtime.releaseObject", json!({}))
        .expect_with_events(
            "Runtime.evaluate",
            vec![json!({
                "method":"Target.targetCreated", "params":{"targetInfo":{
                    "targetId":"new","type":"page","openerId":"T"
                }}
            })],
            json!({"result":{}}),
        )
        .expect("Network.disable", json!({}))
        .expect("Runtime.evaluate", json!({"result":{"value":{}}}))
        .expect("Target.attachToTarget", json!({"sessionId":"new-session"}))
        .expect("Runtime.runIfWaitingForDebugger", json!({}))
        .expect("Page.enable", json!({}))
        .expect("Page.setLifecycleEventsEnabled", json!({}))
        .expect("Runtime.evaluate", json!({"result":{"value":"complete"}}))
        .expect("Runtime.awaitPromise", json!({"result":{"value":true}}))
        .expect("Runtime.releaseObjectGroup", json!({}));
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    engine.set_launched_by_tabref(true);
    let outcome = engine
        .act(
            &session().target_id,
            Target::Id(NodeId(9)),
            Action::Focus,
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    let report = outcome.legacy.unwrap();
    assert_eq!(report.new_tab.as_deref(), Some("new"));
    assert_eq!(report.readback, Some(LegacyReadback::Focus { kept: true }));
    assert!(report.error.is_none());
}

#[test]
fn document_replacement_after_a_scroll_step_is_not_a_refusal() {
    let transport = resolved(proven(ScriptedTransport::new()))
        .expect("Runtime.callFunctionOn", json!({"result":{"value":false}}))
        .expect("Runtime.releaseObject", json!({}));
    let transport = resolved(transport)
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"value":{"moved":true,"movedPx":500}}}),
        )
        .expect("Runtime.releaseObject", json!({}))
        .expect(
            "Page.getFrameTree",
            json!({"frameTree":{"frame":{"id":"F","loaderId":"new"}}}),
        );
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    let outcome = engine
        .act(
            &session().target_id,
            Target::Id(NodeId(9)),
            Action::Scroll(ScrollTo::Until {
                text: "marker".into(),
                dx: 0.0,
                dy: 500.0,
            }),
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    assert!(matches!(
        outcome.delivery,
        Delivery::Uncertain {
            code: UncertainCode::CdpDocumentReplaced,
            ..
        }
    ));
    let error = outcome.legacy.unwrap().error.unwrap();
    assert_eq!(error.kind(), Some("cdp_document_replaced"));
    assert_eq!(
        error.disposition,
        tabref_core::DeliverySemantics::DeliveryUncertain
    );
}

#[test]
fn a_document_replaced_before_press_focus_is_stale_for_ids() {
    let transport = resolved(ScriptedTransport::new())
        .expect("Runtime.callFunctionOn", json!({"result":{"value":{}}}))
        .expect("Runtime.releaseObject", json!({}))
        .expect(
            "Page.getFrameTree",
            json!({"frameTree":{"frame":{"id":"F","loaderId":"new"}}}),
        );
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let target = Resolved {
        token: token(9),
        page: session(),
        id: NodeId(9),
        subject: "{subject}".into(),
        known: Vec::new(),
    };
    let error = engine
        .prepare(
            Some(&target),
            &Action::Press {
                key: "Enter".into(),
                in_target: true,
            },
            ActionNeed::Press,
            deadline(),
        )
        .unwrap_err();
    assert_eq!(error.code, RefusalCode::StaleRef);
    assert_eq!(error.legacy.unwrap().kind(), Some("cdp_document_replaced"));
}

#[test]
fn failed_settle_skips_select_readback() {
    let transport = resolved(proven(ScriptedTransport::new()))
        .expect("Runtime.callFunctionOn", json!({"result":{"value":{}}}))
        .expect("Runtime.releaseObject", json!({}))
        .expect("Page.enable", json!({}))
        .expect("Network.enable", json!({}))
        .expect(
            "Page.getFrameTree",
            json!({"frameTree":{"frame":{"id":"F","loaderId":"L"}}}),
        )
        .expect("Runtime.evaluate", json!({"result":{"value":{}}}))
        .expect("Target.setDiscoverTargets", json!({}));
    let transport = resolved(transport)
        .expect("Runtime.callFunctionOn", json!({"result":{"value":{"options":[{"label":"One","text":"One","value":"1","disabled":false}]}}}))
        .expect("Runtime.releaseObject", json!({}));
    let transport = resolved(transport)
        .expect("Runtime.callFunctionOn", json!({"result":{"value":{"value":"1","label":"One"}}}))
        .expect("Runtime.releaseObject", json!({}))
        .expect_with_events("Runtime.evaluate", vec![
            json!({"method":"Page.navigatedWithinDocument","sessionId":"S","params":{"frameId":"F","url":"about:blank#one"}})
        ], json!({"result": {"result":{"value":0}}}))
        .expect_error("Runtime.evaluate", -32000, "could not sample mutations");
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    let id = NodeId(9);
    engine.sessions.insert(tab.clone(), session());
    engine
        .tokens
        .entry(tab.clone())
        .or_default()
        .insert(id, token(9));
    let outcome = engine
        .act(
            &tab,
            Target::Id(id),
            Action::Select {
                option: "One".into(),
            },
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    let report = outcome.legacy.unwrap();
    assert!(matches!(report.readback, Some(LegacyReadback::Select(_))));
    assert_eq!(
        report.error.unwrap().platform_detail.as_deref(),
        Some("could not sample mutations")
    );
}

const SESSION_GONE: &str = "Session with given id not found";

fn act_on_ref(transport: ScriptedTransport, action: Action) -> Delivery {
    let mut connection = CdpConnection::new(transport.boxed());
    engine_with_id(&mut connection)
        .act(
            &session().target_id,
            Target::Id(NodeId(9)),
            action,
            ActOptions::default(),
            deadline(),
        )
        .unwrap()
        .delivery
}

fn click_ready() -> ScriptedTransport {
    laid_out(
        proven(start_watch(ready(proven(ScriptedTransport::new()))))
            .expect("DOM.scrollIntoViewIfNeeded", json!({})),
        json!([[0, 0, 100, 0, 100, 40, 0, 40]]),
    )
    .expect("DOM.getNodeForLocation", json!({"backendNodeId":9}))
}

#[test]
fn target_gone_on_mouse_release_is_uncertain() {
    let transport = click_ready()
        .expect("Input.dispatchMouseEvent", json!({}))
        .expect_error("Input.dispatchMouseEvent", -32001, SESSION_GONE);
    let sent = transport.sent_log();
    let delivery = act_on_ref(transport, Action::Click { count: 1 });
    assert!(matches!(delivery, Delivery::Uncertain { .. }));
    assert_eq!(
        sent.lock().unwrap().last().unwrap()["params"]["type"],
        "mouseReleased"
    );
}

#[test]
fn target_gone_on_second_click_is_uncertain() {
    let transport = click_ready()
        .expect("Input.dispatchMouseEvent", json!({}))
        .expect("Input.dispatchMouseEvent", json!({}))
        .expect_error("Input.dispatchMouseEvent", -32001, SESSION_GONE);
    let sent = transport.sent_log();
    let delivery = act_on_ref(transport, Action::Click { count: 2 });
    assert!(matches!(delivery, Delivery::Uncertain { .. }));
    assert_eq!(
        sent.lock().unwrap().last().unwrap()["params"]["clickCount"],
        2
    );
}

#[test]
fn target_gone_on_key_up_is_uncertain() {
    let transport =
        start_watch(proven(ready(proven(ScriptedTransport::new()))).expect("DOM.focus", json!({})))
            .expect("Input.dispatchKeyEvent", json!({}))
            .expect("Input.dispatchKeyEvent", json!({}))
            .expect_error("Input.dispatchKeyEvent", -32001, SESSION_GONE);
    let sent = transport.sent_log();
    let delivery = act_on_ref(
        transport,
        Action::Press {
            key: "Enter".into(),
            in_target: true,
        },
    );
    assert!(matches!(delivery, Delivery::Uncertain { .. }));
    assert_eq!(
        sent.lock().unwrap().last().unwrap()["params"]["type"],
        "keyUp"
    );
}

#[test]
fn target_gone_during_first_scroll_step_is_uncertain() {
    let transport = resolved(proven(ScriptedTransport::new()))
        .expect_error("Runtime.callFunctionOn", -32001, SESSION_GONE)
        .expect("Runtime.releaseObject", json!({}));
    let delivery = act_on_ref(
        transport,
        Action::Scroll(ScrollTo::End { dx: 0.0, dy: 500.0 }),
    );
    assert!(matches!(delivery, Delivery::Uncertain { .. }));
}

#[test]
fn whole_value_fill_readback_mismatch_is_delivered_unverified() {
    let transport = resolved(start_watch(ready(proven(ScriptedTransport::new()))))
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"value":{"valueType":"number"}}}),
        )
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"value":{"observed":"33"}}}),
        )
        .expect("Runtime.releaseObject", json!({}));
    let delivery = act_on_ref(transport, Action::Fill { text: "42".into() });
    assert_eq!(delivery, Delivery::Delivered { verified: false });
}
