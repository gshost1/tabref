use tabref_core::contract::{ActionOutcome, Event};

use super::*;
use crate::engine::legacy::binding_tests::capture_after;

const MOVED_URL: &str = "https://example.test/#moved";

#[test]
fn push_state_opt_out_matches_direct_target_trace_and_preserves_the_receipt() {
    let (mut disabled, disabled_methods) = push_state(false);
    let (mut enabled, enabled_methods) = push_state(true);
    let direct = [
        "Target.getTargets",
        "Target.attachToTarget",
        "Target.setDiscoverTargets",
        "Target.setAutoAttach",
        "Target.setAutoAttach",
        "Target.getTargetInfo",
    ];
    assert_eq!(disabled_methods, direct);
    let mut expected_enabled = direct.to_vec();
    expected_enabled.insert(3, "Target.getTargetInfo");
    assert_eq!(enabled_methods, expected_enabled);
    assert!(disabled.events.is_empty());
    assert_eq!(
        enabled.events,
        [Event::Navigated {
            url: "https://example.test/".into()
        }]
    );
    let report = disabled.legacy.as_ref().unwrap();
    assert!(report.settle.same_document);
    assert!(report.error.is_none());
    assert_eq!(report.page.as_ref().unwrap().url, MOVED_URL);
    assert_eq!(
        serde_json::to_vec(&disabled.legacy).unwrap(),
        serde_json::to_vec(&enabled.legacy).unwrap()
    );
    enabled.events.clear();
    disabled.settle.ms = 0;
    enabled.settle.ms = 0;
    assert_eq!(
        serde_json::to_vec(&disabled).unwrap(),
        serde_json::to_vec(&enabled).unwrap()
    );
}

fn push_state(report_navigation_event: bool) -> (ActionOutcome, Vec<String>) {
    let transport = click_after(
        ScriptedTransport::new()
            .expect("Target.getTargets", json!({"targetInfos":[{"type":"page","targetId":"T","url":"https://example.test/","title":"Test"}]}))
            .expect("Target.attachToTarget", json!({"sessionId":"S"}))
            .expect("Runtime.runIfWaitingForDebugger", json!({})),
    )
    .expect("Input.dispatchMouseEvent", json!({}))
    .expect_with_events(
        "Input.dispatchMouseEvent",
        vec![json!({"method":"Page.navigatedWithinDocument","sessionId":"S","params":{
            "frameId":"F","url":MOVED_URL
        }})],
        json!({}),
    )
    .expect("Runtime.evaluate", json!({"result":{}}))
    .expect("Runtime.evaluate", json!({"result":{"value":0}}))
    .expect("Runtime.evaluate", json!({"result":{"value":0}}))
    .expect("Network.disable", json!({}))
    .expect(
        "Runtime.evaluate",
        json!({"result":{"value":{"url":MOVED_URL,"title":"Test"}}}),
    );
    let info = json!({"targetInfo":{"url":MOVED_URL,"title":"Test"}});
    let transport = if report_navigation_event {
        transport.expect("Target.getTargetInfo", info.clone())
    } else {
        transport
    };
    let transport = capture_after(transport)
        .expect(
            "Page.getLayoutMetrics",
            json!({"cssLayoutViewport":{"clientWidth":800,"clientHeight":600}}),
        )
        .expect("Target.getTargetInfo", info);
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let deadline = deadline();
    let targets = tabref_cdp::list_page_targets(&mut connection, deadline).unwrap();
    let tab = &targets[0].target_id;
    let page = tabref_cdp::attach_to_target(&mut connection, tab, deadline).unwrap();
    let mut engine = engine_with_id(&mut connection);
    engine.adopt_session(tab, page);
    let outcome = engine
        .act(
            tab,
            Target::Id(NodeId(9)),
            Action::Click { count: 1 },
            ActOptions {
                follow_late_navigation: false,
                report_navigation_event,
            },
            deadline,
        )
        .unwrap();
    assert_eq!(
        engine.look(tab, None, None, deadline).unwrap().model.url,
        MOVED_URL
    );
    let methods = sent
        .lock()
        .unwrap()
        .iter()
        .filter_map(|request| request["method"].as_str())
        .filter(|method| method.starts_with("Target."))
        .map(str::to_owned)
        .collect();
    (outcome, methods)
}
