use super::*;
use crate::engine::legacy::binding_tests::capture_after;

#[test]
fn ref_click_then_popup_handoff_matches_the_direct_target_sequence() {
    assert_popup_handoff(false);
}

#[test]
fn listing_tabs_waits_for_the_popup_and_look_reuses_the_session() {
    assert_popup_handoff(true);
}

fn assert_popup_handoff(list_first: bool) {
    let transport = click_after(
        ScriptedTransport::new()
            .expect("Target.getTargets", json!({"targetInfos":[{"type":"page","targetId":"T","url":"about:blank","title":""}]}))
            .expect("Target.attachToTarget", json!({"sessionId":"S"}))
            .expect("Runtime.runIfWaitingForDebugger", json!({})),
    )
    .expect("Input.dispatchMouseEvent", json!({}))
    .expect_with_events(
        "Input.dispatchMouseEvent",
        vec![json!({"method":"Target.targetCreated","params":{"targetInfo":{
            "targetId":"popup","openerId":"T","type":"page","url":"about:blank"
        }}})],
        json!({"result":{}}),
    )
    .expect("Runtime.evaluate", json!({"result":{}}))
    .expect("Network.disable", json!({}))
    .expect("Runtime.evaluate", json!({"result":{"value":{}}}))
    .expect("Target.attachToTarget", json!({"sessionId":"popup-session"}))
    .expect("Runtime.runIfWaitingForDebugger", json!({}))
    .expect("Page.enable", json!({}))
    .expect("Page.setLifecycleEventsEnabled", json!({}))
    .expect("Runtime.evaluate", json!({"result":{"value":"loading"}}))
    .expect_with_events(
        "Page.getFrameTree",
        vec![json!({"method":"Page.lifecycleEvent","sessionId":"popup-session","params":{
            "frameId":"F","loaderId":"L","name":"load"
        }})],
        json!({"result":{"frameTree":{"frame":{"id":"F","loaderId":"L"}}}}),
    );
    let transport = if list_first {
        transport.expect(
            "Target.getTargets",
            json!({"targetInfos":[{"type":"page","targetId":"popup","url":"https://example.test/popup","title":"Loaded popup"}]}),
        )
    } else {
        transport
    };
    let transport = capture_after(transport)
        .expect(
            "Page.getLayoutMetrics",
            json!({"cssLayoutViewport":{"clientWidth":800,"clientHeight":600}}),
        )
        .expect(
            "Target.getTargetInfo",
            json!({"targetInfo":{"url":"https://example.test/popup","title":"Loaded popup"}}),
        );
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let deadline = deadline();
    let targets = tabref_cdp::list_page_targets(&mut connection, deadline).unwrap();
    assert_eq!(targets[0].target_id, "T");
    let opener = tabref_cdp::attach_to_target(&mut connection, "T", deadline).unwrap();
    let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
    let tab = opener.target_id.clone();
    engine.adopt_session(&tab, opener);
    let id = NodeId(9);
    engine
        .tokens
        .entry(tab.clone())
        .or_default()
        .insert(id, token(9));
    let outcome = engine
        .act(
            &tab,
            Target::Id(id),
            Action::Click { count: 1 },
            ActOptions::default(),
            deadline,
        )
        .unwrap();
    let popup = outcome.legacy.unwrap().new_tab.unwrap();
    assert_eq!(popup, "popup");
    assert!(
        matches!(&outcome.events[..], [tabref_core::contract::Event::TabOpened { tab, .. }] if tab == &popup)
    );
    assert_eq!(
        sent.lock()
            .unwrap()
            .iter()
            .filter(|request| request["method"] == "Target.attachToTarget")
            .count(),
        1
    );
    if list_first {
        let tabs = engine.tabs(deadline).unwrap();
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].id, popup);
        assert_eq!(tabs[0].url, "https://example.test/popup");
        assert_eq!(tabs[0].title, "Loaded popup");
        assert!(
            engine
                .connection
                .drain_events(|event| event.method == "Page.lifecycleEvent")
                .is_empty()
        );
    }
    let look = engine.look(&popup, None, None, deadline).unwrap();
    assert_eq!(look.model.url, "https://example.test/popup");
    assert_eq!(look.model.title, "Loaded popup");
    assert!(
        engine
            .connection
            .drain_events(|event| event.method == "Page.lifecycleEvent")
            .is_empty()
    );
    let sent = sent.lock().unwrap();
    assert!(
        sent.iter()
            .any(|request| request["sessionId"] == "popup-session"
                && request["method"] == "Runtime.evaluate"
                && request["params"]["expression"] == "document.readyState")
    );
    let methods: Vec<_> = sent
        .iter()
        .filter_map(|request| request["method"].as_str())
        .filter(|method| method.starts_with("Target."))
        .collect();
    let mut expected = vec![
        "Target.getTargets",
        "Target.attachToTarget",
        "Target.setDiscoverTargets",
        "Target.attachToTarget",
        "Target.setAutoAttach",
        "Target.setAutoAttach",
        "Target.getTargetInfo",
    ];
    if list_first {
        expected.insert(4, "Target.getTargets");
    }
    assert_eq!(methods, expected);
    let attached: Vec<_> = sent
        .iter()
        .filter(|request| request["method"] == "Target.attachToTarget")
        .map(|request| request["params"]["targetId"].as_str().unwrap())
        .collect();
    assert_eq!(attached, ["T", "popup"]);
}
