use serde_json::{Value, json};
use tabref_cdp::{CdpTransport, ScriptedTransport};
use tabref_core::contract::{
    ActOptions, Action, Delivery, Engine, EngineConfig, NodeId, Readback, RefusalCode, ScrollTo,
    Target,
};
use tabref_core::{DeliverySemantics, ErrorCode};

use super::{AppError, Deadline, LegacyEngine};
use crate::CdpConnection;
use crate::act::act_fixture::{deadline, proven, resolved, session, token};

#[test]
fn into_view_without_a_rendered_box_refuses_as_not_delivered() {
    let transport = unrendered_scroll(proven(ScriptedTransport::new()));
    let sent = transport.sent_log();
    let mut direct = CdpConnection::new(unrendered_scroll(ScriptedTransport::new()).boxed());
    let expected =
        crate::scroll_into_view(&mut direct, &session(), &token(21), deadline()).unwrap_err();
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    let id = NodeId(7);
    engine.adopt_session(&tab, session());
    engine
        .tokens
        .entry(tab.clone())
        .or_default()
        .insert(id, token(21));
    let error = engine
        .act(
            &tab,
            Target::Id(id),
            Action::Scroll(ScrollTo::Into(id)),
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(error.code, RefusalCode::CdpNodeNotRendered);
    assert_eq!(error.details, json!({"kind":"cdp_node_not_rendered"}));
    let legacy = error.legacy.unwrap();
    assert_eq!(legacy.code, ErrorCode::ActionFailed);
    assert_eq!(legacy.disposition, DeliverySemantics::not_delivered());
    assert_eq!(legacy.message, "DOM node 21 has no rendered box to act on");
    assert_eq!(
        legacy.platform_detail.as_deref(),
        Some("Node does not have a layout object")
    );
    assert_eq!(
        legacy.suggestion.as_deref(),
        Some("The element may be hidden or detached from layout; refresh the snapshot")
    );
    assert_eq!(sent.lock().unwrap()[2]["params"]["backendNodeId"], 21);
    assert_eq!(connection.input_sends(), 1);
    assert_eq!(
        serde_json::to_vec(&legacy).unwrap(),
        serde_json::to_vec(&expected).unwrap()
    );
}

fn unrendered_scroll(transport: ScriptedTransport) -> ScriptedTransport {
    let transport = proven(transport).expect_error(
        "DOM.scrollIntoViewIfNeeded",
        -32000,
        "Node does not have a layout object",
    );
    resolved(transport)
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"type":"object","subtype":"null"}}),
        )
        .expect("Runtime.releaseObject", json!({}))
}

#[test]
fn click_without_a_rendered_box_keeps_the_backend_id_only_in_the_legacy_error() {
    use super::super::action_tests::{engine_with_id, ready, start_watch};

    let transport = unrendered_scroll(start_watch(ready(proven(ScriptedTransport::new()))));
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let error = engine_with_id(&mut connection)
        .act(
            &session().target_id,
            Target::Id(NodeId(9)),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(error.code, RefusalCode::CdpNodeNotRendered);
    assert_eq!(error.details, json!({"kind":"cdp_node_not_rendered"}));
    let legacy = error.legacy.unwrap();
    assert_eq!(legacy.disposition, DeliverySemantics::not_delivered());
    assert_eq!(
        legacy.details.unwrap(),
        json!({"kind":"cdp_node_not_rendered","backend_node_id":9})
    );
    assert!(
        !sent
            .lock()
            .unwrap()
            .iter()
            .any(|request| request["method"] == "Input.dispatchMouseEvent")
    );
}

fn element_reply(transport: ScriptedTransport, value: Value) -> ScriptedTransport {
    resolved(transport)
        .expect("Runtime.callFunctionOn", json!({"result":{"value":value}}))
        .expect("Runtime.releaseObject", json!({}))
}

#[test]
fn expiry_after_two_until_steps_caps_an_unfinished_scroll() {
    for expire_before_probe in [true, false] {
        assert_two_steps(expire_before_probe, false);
    }
}

#[test]
fn confirmed_bottom_wins_over_deadline_expiry() {
    assert_two_steps(true, true);
}

fn assert_two_steps(expire_before_probe: bool, stopped: bool) {
    let transport = proven(ScriptedTransport::new());
    let transport = if stopped {
        transport
    } else {
        element_reply(transport, json!(false))
    };
    let transport = element_reply(transport, json!({"moved":true,"movedPx":600}));
    let transport = if stopped {
        transport
    } else {
        element_reply(transport, json!(false))
    };
    let transport = element_reply(transport, json!({"near":true,"atEnd":stopped}))
        .expect("Network.enable", json!({}));
    let transport = element_reply(transport, json!({"started":1,"atEnd":stopped}));
    let transport = element_reply(transport, json!(true));
    let transport = element_reply(transport, Value::Null);
    let transport =
        element_reply(transport, json!({"atEnd":stopped})).expect("Network.disable", json!({}));
    let sent = transport.sent_log();
    let transport = if expire_before_probe {
        transport
    } else {
        resolved(transport)
            .expect_silence("Runtime.callFunctionOn")
            .expect("Runtime.releaseObject", json!({}))
    };
    let action_deadline = Deadline::after(350).unwrap();
    let mut connection = CdpConnection::new(Box::new(TimeoutOnSilence {
        transport,
        expire_at_cleanup: expire_before_probe.then_some(action_deadline),
    }));
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = session().target_id;
    let id = NodeId(7);
    engine.adopt_session(&tab, session());
    engine
        .tokens
        .entry(tab.clone())
        .or_default()
        .insert(id, token(21));
    let action = if stopped {
        ScrollTo::End { dx: 0.0, dy: 600.0 }
    } else {
        ScrollTo::Until {
            text: "Never present".into(),
            dx: 0.0,
            dy: 600.0,
        }
    };
    let outcome = engine
        .act(
            &tab,
            Target::Id(id),
            Action::Scroll(action),
            ActOptions::default(),
            action_deadline,
        )
        .unwrap();
    assert!(matches!(outcome.delivery, Delivery::Delivered { .. }));
    assert_eq!(
        outcome.readback,
        Some(Readback::Scroll {
            moved_px: 600,
            at_end: stopped,
            site: "element".into()
        })
    );
    let head = outcome.legacy.unwrap().scroll_head.unwrap();
    assert_eq!(head.steps, 2);
    assert_eq!(head.capped, !stopped);
    assert!(!head.found);
    assert_eq!(head.end_confirmed, stopped);
    if expire_before_probe {
        assert_eq!(
            sent.lock().unwrap().last().unwrap()["method"],
            "Network.disable"
        );
    }
}

struct TimeoutOnSilence {
    transport: ScriptedTransport,
    expire_at_cleanup: Option<Deadline>,
}

impl CdpTransport for TimeoutOnSilence {
    fn send_text(&mut self, text: &str, deadline: Deadline) -> Result<(), AppError> {
        if let Some(action_deadline) = self.expire_at_cleanup
            && serde_json::from_str::<Value>(text)?["method"] == "Network.disable"
        {
            std::thread::sleep(action_deadline.remaining());
        }
        self.transport.send_text(text, deadline)
    }

    fn receive_text(&mut self, deadline: Deadline) -> Result<String, AppError> {
        match self.transport.receive_text(deadline) {
            Err(error) if tabref_cdp::is_timeout(&error) => {
                std::thread::sleep(deadline.remaining());
                Err(deadline.timeout_error())
            }
            result => result,
        }
    }

    fn poll_text(&mut self) -> Result<Option<String>, AppError> {
        self.transport.poll_text()
    }
}

#[test]
fn a_step_that_exhausts_the_deadline_caps_the_loop_on_step_one_or_five() {
    for (completed, action) in [
        (0, ScrollTo::End { dx: 0.0, dy: 1.0 }),
        (
            4,
            ScrollTo::Until {
                dx: 0.0,
                dy: 1.0,
                text: "marker".into(),
            },
        ),
    ] {
        let until = matches!(action, ScrollTo::Until { .. });
        let mut transport = ScriptedTransport::new();
        if until {
            transport = transport.expect("Runtime.evaluate", json!({"result":{"value":false}}));
        }
        for _ in 0..completed {
            transport = transport.expect(
                "Runtime.evaluate",
                json!({"result":{"value":{"moved":true,"movedPx":1}}}),
            );
            if until {
                transport = transport.expect("Runtime.evaluate", json!({"result":{"value":false}}));
            }
        }
        let transport = transport.expect_silence("Runtime.evaluate");
        let mut connection = CdpConnection::new(Box::new(TimeoutOnSilence {
            transport,
            expire_at_cleanup: None,
        }));
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let tab = session().target_id;
        engine.adopt_session(&tab, session());
        let outcome = engine
            .act(
                &tab,
                Target::Page,
                Action::Scroll(action),
                ActOptions::default(),
                Deadline::after(150).unwrap(),
            )
            .unwrap();
        assert_eq!(engine.connection.input_sends(), u64::from(completed) + 1);
        assert!(matches!(outcome.delivery, Delivery::Delivered { .. }));
        assert_eq!(
            outcome.readback,
            Some(Readback::Scroll {
                moved_px: i32::try_from(completed).unwrap(),
                at_end: false,
                site: "page".into()
            })
        );
        let report = outcome.legacy.unwrap();
        assert!(report.error.is_none());
        let head = report.scroll_head.unwrap();
        assert_eq!(head.steps, completed);
        assert!(head.capped);
        assert!(!head.found);
        assert!(!head.end_confirmed);
    }
}
