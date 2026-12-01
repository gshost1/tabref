use serde_json::json;
use tabref_cdp::ScriptedTransport;
use tabref_core::contract::legacy::LegacyReadback;
use tabref_core::contract::{
    ActOptions, Action, Engine, EngineConfig, NodeId, RefusalCode, Target,
};

use super::LegacyEngine;
use super::resolve::Resolved;
use crate::act::act_fixture::{deadline, proven, resolved, session, token};
use crate::{ActionNeed, CdpConnection};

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
            (ActionNeed::Press, true),
            deadline(),
        )
        .unwrap_err();
    assert_eq!(error.code, RefusalCode::StaleRef);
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
