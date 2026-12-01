use super::*;
use crate::PageInfo;
use crate::engine::legacy::binding_tests::capture_after;

#[test]
fn ref_click_then_popup_handoff_matches_the_direct_target_sequence() {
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
    .expect("Runtime.evaluate", json!({"result":{"value":"complete"}}));
    let transport = capture_after(transport).expect(
        "Target.getTargetInfo",
        json!({"targetInfo":{"url":"about:blank","title":""}}),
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
    let page = tabref_cdp::attach_to_target(&mut connection, &popup, deadline).unwrap();
    tabref_cdp::wait_for_load(&mut connection, &page, deadline).unwrap();
    crate::snapshot_page(&mut connection, &page, deadline).unwrap();
    PageInfo::read(&mut connection, &popup, deadline).unwrap();
    let sent = sent.lock().unwrap();
    let methods: Vec<_> = sent
        .iter()
        .filter_map(|request| request["method"].as_str())
        .filter(|method| method.starts_with("Target."))
        .collect();
    assert_eq!(
        methods,
        [
            "Target.getTargets",
            "Target.attachToTarget",
            "Target.setDiscoverTargets",
            "Target.attachToTarget",
            "Target.setAutoAttach",
            "Target.setAutoAttach",
            "Target.getTargetInfo",
        ]
    );
    let attached: Vec<_> = sent
        .iter()
        .filter(|request| request["method"] == "Target.attachToTarget")
        .map(|request| request["params"]["targetId"].as_str().unwrap())
        .collect();
    assert_eq!(attached, ["T", "popup"]);
}
