use serde_json::json;
use tabref_cdp::ScriptedTransport;
use tabref_core::contract::{
    ActOptions, Action, Engine, EngineConfig, Locator, NodeId, Refusal, RefusalCode, ScrollTo,
    Target,
};

use super::action_tests::{click_ready, engine_with_id};
use super::binding_tests::{capture, identity, look_capture};
use super::resolve::{Resolved, ResolvedTarget};
use super::{LegacyEngine, control_id};
use crate::CdpConnection;
use crate::act::act_fixture::{deadline, proven, resolved, session, token};
use crate::tree::snapshot_fixture::main_frame_only;

#[path = "resolve_block_tests.rs"]
mod blocks;
#[path = "resolve_hidden_tests.rs"]
mod hidden;

const CLICK: Action = Action::Click { count: 1 };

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
    let target = ResolvedTarget::Element(Resolved {
        token: token(9),
        page: session(),
        id: NodeId(9),
        subject: "{subject}".into(),
        known: Vec::new(),
        css_file_input: None,
    });
    engine
        .action_preflight(
            &target,
            &Action::Press {
                key: "Enter".into(),
                in_target: true,
            },
            deadline(),
        )
        .unwrap();
    let ResolvedTarget::Element(target) = target else {
        unreachable!()
    };
    let error = engine.focus_for_press(&target, deadline()).unwrap_err();
    assert_eq!(error.code, RefusalCode::StaleRef);
    assert_eq!(error.legacy.unwrap().kind(), Some("cdp_document_replaced"));
}

fn compare_refusal(
    transport: impl Fn() -> ScriptedTransport,
    setup: impl Fn(&mut LegacyEngine<'_>),
    target: &Target,
    action: &Action,
) -> Refusal {
    let run = |resolve_only| {
        let transport = transport();
        let sent = transport.sent_log();
        let mut connection = CdpConnection::new(transport.boxed());
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let tab = session().target_id;
        engine.adopt_session(&tab, session());
        setup(&mut engine);
        let result = if resolve_only {
            engine
                .resolve(&tab, target, Some(action), deadline())
                .unwrap_err()
        } else {
            engine
                .act(
                    &tab,
                    target.clone(),
                    action.clone(),
                    ActOptions::default(),
                    deadline(),
                )
                .unwrap_err()
        };
        assert_eq!(engine.connection.input_sends(), 0);
        (result, sent)
    };
    let (expected, act_sent) = run(false);
    let (actual, resolve_sent) = run(true);
    assert_eq!(actual, expected);
    assert_eq!(*resolve_sent.lock().unwrap(), *act_sent.lock().unwrap());
    actual
}

#[test]
fn resolve_matches_cold_miss_and_bound_stale_refusals() {
    let target = Target::Id(control_id(&token(9)));
    let cold = compare_refusal(look_capture, |_| {}, &target, &CLICK);
    assert_eq!(cold.code, RefusalCode::StaleRef);
    assert_eq!(cold.legacy.unwrap().message, "{ref} is not in its snapshot");
    let stale_fixtures: [fn(ScriptedTransport) -> ScriptedTransport; 2] = [
        |transport| {
            proven(transport).expect("Accessibility.getPartialAXTree", identity("Delete", false))
        },
        |transport: ScriptedTransport| {
            transport.expect(
                "Page.getFrameTree",
                json!({"frameTree":{"frame":{"id":"F","loaderId":"new"}}}),
            )
        },
    ];
    for fixture in stale_fixtures {
        let drift = compare_refusal(
            || fixture(ScriptedTransport::new()),
            |engine| {
                engine.bind_snapshot(
                    &session().target_id,
                    vec![(token(9), "button".into(), Some("Save".into()))],
                )
            },
            &target,
            &CLICK,
        );
        assert_eq!(drift.code, RefusalCode::StaleRef);
        assert!(drift.legacy.unwrap().message.ends_with("{fresh}"));
    }
}

#[test]
fn resolve_matches_scroll_block_lookup_refusals_but_click_rejects_before_lookup() {
    let target = Target::Block("Files".into());
    let scroll = Action::Scroll(ScrollTo::By { dx: 0.0, dy: 50.0 });
    let missing = compare_refusal(look_capture, |_| {}, &target, &scroll);
    assert_eq!(missing.code, RefusalCode::LocateNotFound);
    assert_eq!(missing.details["kind"], "block");
    let transport = ScriptedTransport::new();
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    let wrong = engine
        .act(
            &session().target_id,
            target,
            CLICK,
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(wrong.code, RefusalCode::TargetKind);
    assert_eq!(
        wrong.details,
        json!({"kind":"target_kind","verb":"click","target_kind":"a block","label":"Files"})
    );
    assert!(sent.lock().unwrap().is_empty());
}

fn two_scroll_blocks() -> ScriptedTransport {
    block_capture("Files", &[true, true])
}

fn block_capture(second_label: &str, scrollable: &[bool]) -> ScriptedTransport {
    let dom = json!({
        "strings": ["#document", "SECTION", "#text", "First", "Second", "MAIN", "block", "visible", "static", "aria-label", "Files", second_label],
        "documents": [{
            "frameId": 5,
            "nodes": {
                "parentIndex": [-1, 0, 1, 0, 3],
                "nodeType": [9, 1, 3, 1, 3],
                "nodeName": [0, 1, 2, 1, 2],
                "nodeValue": [-1, -1, 3, -1, 4],
                "backendNodeId": [1, 20, 21, 30, 31],
                "attributes": [[], [9, 10], [], [9, 11], []]
            },
            "layout": {
                "nodeIndex": [1, 2, 3, 4],
                "bounds": [[0, 0, 80, 20], [0, 0, 25, 20], [0, 20, 80, 20], [0, 20, 25, 20]],
                "styles": [[6, 7, 8], [6, 7, 8], [6, 7, 8], [6, 7, 8]]
            }
        }]
    });
    let transport = ScriptedTransport::new()
        .expect("Target.setAutoAttach", json!({}))
        .expect("Page.getFrameTree", main_frame_only())
        .expect("DOMSnapshot.captureSnapshot", dom)
        .expect(
            "Accessibility.getFullAXTree",
            json!({"nodes":[
                {"nodeId":"1","backendDOMNodeId":1,"role":{"value":"RootWebArea"}}
            ]}),
        )
        .expect("Target.setAutoAttach", json!({}))
        .expect(
            "Page.getLayoutMetrics",
            json!({"cssLayoutViewport":{"clientWidth":800,"clientHeight":600}}),
        )
        .expect(
            "Target.getTargetInfo",
            json!({"targetInfo":{"title":"Test"}}),
        );
    scrollable
        .iter()
        .fold(transport, |transport, is_scrollable| {
            transport
                .expect("Page.getFrameTree", main_frame_only())
                .expect("DOM.resolveNode", json!({"object":{"objectId":"O"}}))
                .expect(
                    "Runtime.callFunctionOn",
                    json!({"result":{"value":is_scrollable}}),
                )
                .expect("Runtime.releaseObject", json!({}))
        })
}

#[test]
fn resolve_matches_ambiguous_scroll_blocks_and_their_candidates() {
    let result = compare_refusal(
        two_scroll_blocks,
        |_| {},
        &Target::Block("Files".into()),
        &Action::Scroll(ScrollTo::By { dx: 0.0, dy: 50.0 }),
    );
    assert_eq!(result.code, RefusalCode::LocateAmbiguous);
    assert_eq!(result.candidates.len(), 2);
    assert_eq!(result.details["kind"], "block");
}

#[test]
fn resolve_addresses_a_disabled_control_without_actionability_polling() {
    let tab = session().target_id;
    let target = Target::Id(NodeId(9));
    let address = || {
        let mut disabled = identity("Save", false);
        disabled["nodes"][0]["properties"] =
            json!([{"name":"disabled","value":{"type":"boolean","value":true}}]);
        proven(ScriptedTransport::new()).expect("Accessibility.getPartialAXTree", disabled)
    };
    let transport = address();
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    engine
        .identities
        .entry(tab.clone())
        .or_default()
        .insert(NodeId(9), ("button".into(), Some("Save".into())));
    assert_eq!(
        engine
            .resolve(&tab, &target, Some(&CLICK), deadline())
            .unwrap(),
        NodeId(9)
    );
    assert_eq!(sent.lock().unwrap().len(), 2);

    let mut transport = resolved(address());
    transport = transport
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"value":{"blocker":"disabled"}}}),
        )
        .expect("Runtime.releaseObject", json!({}));
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    engine
        .identities
        .entry(tab.clone())
        .or_default()
        .insert(NodeId(9), ("button".into(), Some("Save".into())));
    let result = engine
        .act(
            &tab,
            target,
            CLICK,
            ActOptions::default(),
            tabref_core::Deadline::after(100).unwrap(),
        )
        .unwrap_err();
    assert_eq!(result.code, RefusalCode::ElementDisabled);
}

#[test]
fn read_resolution_refuses_unsupported_targets_as_see() {
    let mut connection = CdpConnection::new(ScriptedTransport::new().boxed());
    let mut engine = engine_with_id(&mut connection);
    for (target, kind) in [
        (Target::Page, "the page"),
        (Target::Css("button".into()), "a selector"),
    ] {
        let error = engine
            .resolve(&session().target_id, &target, None, deadline())
            .unwrap_err();
        assert_eq!(error.code, RefusalCode::TargetKind);
        assert_eq!(error.details["verb"], "see");
        assert_eq!(error.details["target_kind"], kind);
    }
}

#[test]
fn resolve_returns_the_addressed_id_without_input_or_settle() {
    let tab = session().target_id;
    let target = Target::Id(NodeId(9));
    let transport = proven(ScriptedTransport::new());
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    let id = engine
        .resolve(&tab, &target, Some(&CLICK), deadline())
        .unwrap();
    assert_eq!(engine.connection.input_sends(), 0);
    let methods: Vec<_> = sent
        .lock()
        .unwrap()
        .iter()
        .map(|request| request["method"].clone())
        .collect();
    assert_eq!(methods, ["Page.getFrameTree"]);

    let transport = click_ready()
        .expect("Input.dispatchMouseEvent", json!({}))
        .expect_error(
            "Input.dispatchMouseEvent",
            -32001,
            "Session with given id not found",
        );
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let result = engine_with_id(&mut connection)
        .act(&tab, target, CLICK, ActOptions::default(), deadline())
        .unwrap();
    assert_eq!(result.target, id);
    assert!(
        sent.lock()
            .unwrap()
            .iter()
            .any(|request| request["method"] == "Input.dispatchMouseEvent")
    );
}

#[test]
fn resolve_without_an_action_uses_read_intent() {
    let transport = proven(ScriptedTransport::new());
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let id = engine_with_id(&mut connection)
        .resolve(
            &session().target_id,
            &Target::Id(NodeId(9)),
            None,
            deadline(),
        )
        .unwrap();
    assert_eq!(id, NodeId(9));
    assert_eq!(sent.lock().unwrap().len(), 1);
}

#[test]
fn resolve_uses_the_actions_locator_intent() {
    let target = Target::Locate(Locator {
        name: Some("Go".into()),
        ..Locator::default()
    });
    let refusal = compare_refusal(
        capture,
        |_| {},
        &target,
        &Action::Select {
            option: "XL".into(),
        },
    );
    assert_eq!(refusal.code, RefusalCode::LocateNotFound);
    let mut connection = CdpConnection::new(capture().boxed());
    let mut engine = engine_with_id(&mut connection);
    let mut expected = token(20);
    expected.frame_id = "MAIN".into();
    expected.loader_id = "LM".into();
    assert_eq!(
        engine
            .resolve(&session().target_id, &target, None, deadline())
            .unwrap(),
        control_id(&expected),
    );
}
