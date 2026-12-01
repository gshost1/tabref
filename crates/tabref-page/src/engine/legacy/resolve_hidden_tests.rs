use super::*;

fn bound_engine(connection: &mut CdpConnection) -> LegacyEngine<'_> {
    let tab = session().target_id;
    let mut engine = LegacyEngine::new(connection, EngineConfig::default(), None);
    engine.adopt_session(&tab, session());
    engine.bind_snapshot(&tab, vec![(token(9), "button".into(), Some("Save".into()))]);
    engine
}

#[test]
fn action_address_allows_hidden_drift_without_waiting_but_read_refuses_it() {
    let tab = session().target_id;
    let id = control_id(&token(9));
    let target = Target::Id(id);
    let address = || {
        proven(ScriptedTransport::new())
            .expect("Accessibility.getPartialAXTree", identity("Renamed", true))
    };
    for action in [Some(&CLICK), None] {
        let transport = address();
        let sent = transport.sent_log();
        let mut connection = CdpConnection::new(transport.boxed());
        let result = bound_engine(&mut connection).resolve(&tab, &target, action, deadline());
        if action.is_some() {
            assert_eq!(result.unwrap(), id);
        } else {
            let refusal = result.unwrap_err();
            assert_eq!(refusal.code, RefusalCode::StaleRef);
            assert_eq!(refusal.legacy.unwrap().kind(), Some("cdp_node_drift"));
        }
        let sent = sent.lock().unwrap();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0]["method"], "Page.getFrameTree");
        assert_eq!(sent[1]["method"], "Accessibility.getPartialAXTree");
    }

    let transport = resolved(address())
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"value":{"blocker":"hidden"}}}),
        )
        .expect("Runtime.releaseObject", json!({}));
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = bound_engine(&mut connection);
    let refusal = engine
        .act(
            &tab,
            target,
            CLICK,
            ActOptions::default(),
            tabref_core::Deadline::after(100).unwrap(),
        )
        .unwrap_err();
    assert_eq!(refusal.code, RefusalCode::ElementHidden);
    assert_eq!(engine.connection.input_sends(), 0);
    assert_eq!(sent.lock().unwrap()[4]["method"], "Runtime.callFunctionOn");
}
