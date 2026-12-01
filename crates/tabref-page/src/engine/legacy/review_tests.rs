use std::path::PathBuf;
use std::time::Instant;

use serde_json::json;
use tabref_cdp::ScriptedTransport;
use tabref_core::contract::{
    ActOptions, Action, Delivery, Engine, EngineConfig, Locator, NodeId, RefusalCode, ScrollTo,
    Target,
};
use tabref_core::{AccessibilityNode, DeliverySemantics};

use super::super::shared::dispatch::dispatch;
use super::super::shared::outcomes::standalone_error;
use super::super::shared::refusals::input_error;
use super::LegacyEngine;
use super::resolve::{Resolved, field_then_control};
use crate::act::act_fixture::{deadline, laid_out, proven, session, token};
use crate::{CdpConnection, LocateIntent, locate};

#[test]
fn mouse_release_timeout_after_mouse_press_is_uncertain_not_a_refusal() {
    let transport = laid_out(
        proven(ScriptedTransport::new()).expect("DOM.scrollIntoViewIfNeeded", json!({})),
        json!([[0, 0, 100, 0, 100, 40, 0, 40]]),
    )
    .expect("DOM.getNodeForLocation", json!({ "backendNodeId": 9 }))
    .expect("Input.dispatchMouseEvent", json!({}))
    .expect_silence("Input.dispatchMouseEvent");
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let target = Resolved {
        token: token(9),
        page: session(),
        id: NodeId(9),
        subject: "{subject}".into(),
        known: Vec::new(),
        css_file_input: None,
    };
    let result = dispatch(
        engine.connection,
        (&target.page, &target.token),
        Action::Click { count: 1 },
        (&mut Default::default(), false),
        deadline(),
    );
    let sent_input = engine.connection.input_sends() > 0;
    let error = input_error(result.unwrap_err(), sent_input).unwrap();
    assert_eq!(error.disposition, DeliverySemantics::Unknown);
    let outcome =
        standalone_error(target.id, 0, Instant::now(), error.clone(), sent_input).unwrap();
    assert!(matches!(outcome.delivery, Delivery::Uncertain { .. }));
    assert_eq!(outcome.legacy.unwrap().error, Some(error));
    let sent = sent.lock().unwrap();
    assert_eq!(sent[5]["params"]["type"], "mousePressed");
    assert_eq!(sent[6]["params"]["type"], "mouseReleased");
}

#[test]
fn action_target_event_processing_leaves_dialogs_buffered() {
    let dialog = json!({
        "method": "Page.javascriptDialogOpening", "sessionId": "S",
        "params": {"type": "alert", "message": "notice", "late": true}
    });
    let popup = json!({
        "method": "Target.targetCreated",
        "params": {"targetInfo":{"type":"page","targetId":"new","openerId":"T"}}
    });
    let transport = ScriptedTransport::new()
        .push_inbound(dialog.clone())
        .push_inbound(popup.clone())
        .expect("Page.handleJavaScriptDialog", json!({}))
        .expect_with_events(
            "Runtime.evaluate",
            vec![dialog, popup],
            json!({"result": {}}),
        )
        .expect("Page.handleJavaScriptDialog", json!({}));
    let mut connection = CdpConnection::new(transport.boxed());
    connection.poll_pending(deadline()).unwrap();
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    engine.discard_target_events();
    assert!(engine.capture_target_events(&"T".into()).is_none());
    assert_eq!(
        engine
            .connection
            .drain_events(|event| event.method == crate::DIALOG_OPENING)
            .len(),
        1
    );
    engine
        .connection
        .call("Runtime.evaluate", json!({}), Some("S"), deadline())
        .unwrap();
    assert_eq!(
        engine.capture_target_events(&"T".into()).as_deref(),
        Some("new")
    );
    let dialog = engine
        .connection
        .drain_events(|event| event.method == crate::DIALOG_OPENING);
    assert_eq!(dialog[0].params["late"], true);
    assert_eq!(dialog[0].params["answer"]["accept"], true);
}

#[test]
fn hidden_drift_waits_for_visibility_before_rechecking_identity() {
    let ax = |name, ignored| {
        json!({ "nodes": [{
        "nodeId":"1", "backendDOMNodeId":9, "ignored":ignored,
        "role":{"type":"role","value":"button"},
        "name":{"type":"computedString","value": name}
    }] })
    };
    let transport = proven(ScriptedTransport::new())
        .expect("Accessibility.getPartialAXTree", ax("Hidden", true));
    let transport = crate::act::act_fixture::resolved(transport)
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"value":{"ready":true}}}),
        )
        .expect("Runtime.releaseObject", json!({}));
    let transport = proven(transport).expect("Accessibility.getPartialAXTree", ax("Save", false));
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
    engine
        .identities
        .entry(tab.clone())
        .or_default()
        .insert(id, ("button".into(), Some("Save".into())));
    assert_eq!(
        engine
            .element(&tab, id, LocateIntent::Click, deadline())
            .unwrap(),
        token(9)
    );
}

#[test]
fn the_initial_until_probe_refuses_before_any_scroll() {
    let transport =
        ScriptedTransport::new().expect_error("Runtime.evaluate", -32000, "probe failed");
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    engine.sessions.insert(tab.clone(), session());
    let error = engine
        .act(
            &tab,
            Target::Page,
            Action::Scroll(ScrollTo::Until {
                text: "marker".into(),
                dx: 0.0,
                dy: 1.0,
            }),
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(error.code, RefusalCode::CdpProtocolError);
}

#[test]
fn focus_prefers_a_field_and_falls_back_to_a_control_only_on_not_found() {
    let mut tree = AccessibilityNode::default();
    for (role, backend) in [("button", 1), ("textfield", 2)] {
        let mut node = AccessibilityNode {
            role: role.into(),
            ..Default::default()
        };
        node.identity.name = Some("Email".into());
        node.identity.retained_object = Some(token(backend).to_string());
        tree.children.push(node);
    }
    let locator = Locator {
        name: Some("Email".into()),
        ..Locator::default()
    };
    let find =
        |tree: &AccessibilityNode| field_then_control(|intent| locate(tree, &locator, intent));
    assert_eq!(find(&tree).unwrap().token.backend_node_id, 2);
    tree.children.pop();
    assert_eq!(find(&tree).unwrap().token.backend_node_id, 1);

    let error = tabref_core::AppError::internal("capture failed");
    assert_eq!(
        field_then_control::<()>(|intent| {
            assert_eq!(intent, LocateIntent::Fill);
            Err(error.clone())
        })
        .unwrap_err(),
        error
    );
}

#[test]
fn download_events_enable_with_or_without_a_folder_and_browser_errors_are_ignored() {
    let transport = ScriptedTransport::new()
        .expect_error("Browser.setDownloadBehavior", -32601, "not supported")
        .expect_error("Browser.setDownloadBehavior", -32601, "not supported");
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    LegacyEngine::new(&mut connection, EngineConfig::default(), None)
        .enable_action_downloads(deadline())
        .unwrap();
    let folder = PathBuf::from("test-downloads");
    LegacyEngine::new(
        &mut connection,
        EngineConfig::default(),
        Some(folder.clone()),
    )
    .enable_action_downloads(deadline())
    .unwrap();
    let sent = sent.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(
        sent[0]["params"],
        json!({"behavior":"default","eventsEnabled":true})
    );
    assert_eq!(
        sent[1]["params"],
        json!({
            "behavior": "allowAndName",
            "downloadPath": folder,
            "eventsEnabled": true,
        })
    );
}

#[test]
fn actions_reject_a_relabelled_id_before_input() {
    let transport = proven(ScriptedTransport::new()).expect(
        "Accessibility.getPartialAXTree",
        json!({ "nodes": [{
            "nodeId": "1", "backendDOMNodeId": 9,
            "role": { "type": "role", "value": "button" },
            "name": { "type": "computedString", "value": "Delete" },
        }] }),
    );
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
    engine
        .identities
        .entry(tab.clone())
        .or_default()
        .insert(id, ("button".into(), Some("Save".into())));
    let refused = engine
        .act(
            &tab,
            Target::Id(id),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(refused.code, RefusalCode::StaleRef);
    assert_eq!(
        refused.legacy.unwrap().message,
        "{ref} changed since its snapshot{fresh}"
    );
}

#[test]
fn old_document_ids_are_stale_and_non_element_ids_are_the_wrong_kind() {
    let replaced = json!({ "frameTree": { "frame": { "id": "F", "loaderId": "new" } } });
    let transport = (0..4).fold(ScriptedTransport::new(), |transport, _| {
        transport.expect("Page.getFrameTree", replaced.clone())
    });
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
    for action in [
        Action::SetChecked(true),
        Action::Upload { files: Vec::new() },
        Action::Scroll(ScrollTo::Into(id)),
    ] {
        let error = engine
            .act(
                &tab,
                Target::Id(id),
                action,
                ActOptions::default(),
                deadline(),
            )
            .unwrap_err();
        assert_eq!(error.code, RefusalCode::StaleRef);
        let legacy = error.legacy.unwrap();
        assert_eq!(legacy.kind(), Some("cdp_document_replaced"));
        assert_eq!(
            legacy.message,
            "Frame F no longer shows the document DOM node 9 was read from{fresh}"
        );
    }
    assert_eq!(
        engine
            .screenshot(&tab, Some(id), deadline())
            .unwrap_err()
            .kind(),
        Some("cdp_document_replaced")
    );
    let text = NodeId(10);
    engine
        .non_elements
        .entry(tab.clone())
        .or_default()
        .insert(text);
    let error = engine
        .act(
            &tab,
            Target::Id(text),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(error.code, RefusalCode::TargetKind);
}

#[test]
fn until_checks_text_after_the_sixtieth_step() {
    let answer = |value| json!({ "result": { "value": value } });
    let transport = ScriptedTransport::new().expect("Runtime.evaluate", answer(json!(false)));
    let transport = (1..=60).fold(transport, |transport, step| {
        transport
            .expect(
                "Runtime.evaluate",
                answer(json!({ "moved": true, "movedPx": 1 })),
            )
            .expect("Runtime.evaluate", answer(json!(step == 60)))
    });
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    engine.sessions.insert(tab.clone(), session());
    let outcome = engine
        .act(
            &tab,
            Target::Page,
            Action::Scroll(ScrollTo::Until {
                text: "marker".into(),
                dx: 0.0,
                dy: 1.0,
            }),
            ActOptions::default(),
            deadline(),
        )
        .unwrap();
    let head = outcome.legacy.unwrap().scroll_head.unwrap();
    assert_eq!(head.steps, 60);
    assert!(head.found);
    assert!(!head.capped);
}
