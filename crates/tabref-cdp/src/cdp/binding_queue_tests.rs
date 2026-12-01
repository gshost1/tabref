use serde_json::{Value, json};
use tabref_core::Deadline;

use crate::{BindingCall, BindingEvent, CdpConnection, ScriptedTransport};

fn binding(name: &str, payload: &str) -> Value {
    json!({
        "method": "Runtime.bindingCalled",
        "params": { "name": name, "executionContextId": 42, "payload": payload },
        "sessionId": "S"
    })
}

#[test]
fn dom_reset_sends_notify_only_the_watched_session_before_the_reply() {
    let methods = [
        "DOM.getDocument",
        "DOM.getFlattenedDocument",
        "DOM.disable",
        "DOM.enable",
    ];
    let transport = methods
        .into_iter()
        .fold(ScriptedTransport::new(), |transport, method| {
            transport
                .expect(method, json!({}))
                .expect(method, json!({}))
        });
    let mut connection = CdpConnection::new(transport.boxed());
    connection.watch_binding_sessions("mirror", "S", "world");
    let deadline = Deadline::after(1_000).unwrap();
    for method in methods {
        let id = connection
            .send(method, json!({}), Some("S"), deadline)
            .unwrap();
        assert!(matches!(
            connection.take_binding_events("mirror").as_slice(),
            [BindingEvent::Lifecycle(event)] if event.method == "DOM.bindingInvalidated"
                && event.session_id.as_deref() == Some("S") && event.params["method"] == method
        ));
        connection.reply(id, deadline).unwrap();
        connection
            .call(method, json!({}), Some("other"), deadline)
            .unwrap();
        assert!(connection.take_binding_events("mirror").is_empty());
    }
}

#[test]
fn already_enabled_dom_does_not_notify_until_disabled() {
    let transport = ScriptedTransport::new()
        .expect("DOM.enable", json!({}))
        .expect("DOM.enable", json!({}))
        .expect("DOM.disable", json!({}))
        .expect("DOM.enable", json!({}));
    let mut conn = CdpConnection::new(transport.boxed());
    conn.watch_binding_sessions("mirror", "S", "world");
    let deadline = Deadline::after(1_000).unwrap();
    let mut call = |method| {
        conn.call(method, json!({}), Some("S"), deadline).unwrap();
        conn.take_binding_events("mirror")
    };
    assert_eq!(call("DOM.enable").len(), 1);
    assert!(call("DOM.enable").is_empty());
    assert_eq!(call("DOM.disable").len(), 1);
    assert_eq!(call("DOM.enable").len(), 1);
}

#[test]
fn only_registered_bindings_survive_legacy_buffer_consumption_and_eviction() {
    let transport = ScriptedTransport::new()
        .expect_with_events(
            "Runtime.evaluate",
            [binding("mirror", "first")]
                .into_iter()
                .chain(
                    (0..1030)
                        .map(|n| json!({ "method": "Network.dataReceived", "params": { "n": n } })),
                )
                .chain([binding("other", "ordinary")])
                .collect(),
            json!({ "result": {} }),
        )
        .expect_with_events(
            "Runtime.evaluate",
            vec![binding("mirror", "second"), binding("other", "discarded")],
            json!({ "result": {} }),
        );
    let mut connection = CdpConnection::new(transport.boxed());
    connection.register_binding("mirror");
    let deadline = Deadline::after(1_000).unwrap();
    connection
        .call("Runtime.evaluate", json!({}), Some("S"), deadline)
        .unwrap();
    assert_eq!(connection.dropped_event_count(), 7);
    let last = connection.take_events().pop().unwrap();
    assert_eq!(last.params["payload"], "ordinary");
    connection
        .call("Runtime.evaluate", json!({}), Some("S"), deadline)
        .unwrap();
    connection.discard_events(|_| true);
    assert!(connection.take_events().is_empty());
    assert_eq!(
        connection.take_binding_calls("mirror"),
        ["first", "second"].map(|payload| BindingCall {
            session_id: Some("S".to_owned()),
            context_id: 42,
            payload: payload.to_owned(),
        })
    );
}

#[test]
fn bounded_queue_keeps_prefix_and_flags_loss_until_acknowledged() {
    let transport = ScriptedTransport::new()
        .push_inbound(binding("mirror", "a"))
        .push_inbound(binding("mirror", "b"))
        .push_inbound(binding("mirror", "c"));
    let mut connection = CdpConnection::new(transport.boxed());
    connection.register_binding("mirror");
    connection.bindings.as_deref_mut().unwrap().cap = size_of::<BindingEvent>() + 2;
    connection
        .poll_pending(Deadline::after(1_000).unwrap())
        .unwrap();
    assert_eq!(connection.take_binding_calls("mirror")[0].payload, "a");
    assert!(connection.take_binding_overflow("mirror"));
    assert!(!connection.take_binding_overflow("mirror"));
    assert!(connection.take_events().is_empty());
}

#[test]
fn watched_lifecycle_preserves_wire_order_and_leaves_legacy_events_available() {
    let transport = ScriptedTransport::new()
        .push_inbound(json!({
            "method": "Runtime.executionContextCreated", "sessionId": "S",
            "params": { "context": { "name": "mirror-world", "id": 42 } }
        }))
        .push_inbound(binding("mirror", "hello"))
        .push_inbound(json!({
            "method": "Runtime.executionContextDestroyed", "sessionId": "S",
            "params": { "executionContextId": 42 }
        }));
    let mut connection = CdpConnection::new(transport.boxed());
    connection.watch_binding_sessions("mirror", "S", "mirror-world");
    connection
        .poll_pending(Deadline::after(1_000).unwrap())
        .unwrap();
    assert_eq!(connection.take_events().len(), 2);
    let events = connection.take_binding_events("mirror");
    assert!(matches!(events.as_slice(),
        [BindingEvent::Lifecycle(created), BindingEvent::Call(call), BindingEvent::Lifecycle(destroyed)]
            if created.method == "Runtime.executionContextCreated"
                && call.payload == "hello"
                && destroyed.method == "Runtime.executionContextDestroyed"
    ));
}

#[test]
fn watched_dom_flood_does_not_evict_a_dialog_or_other_sessions_events() {
    let dom = |method, session| json!({"method":method,"sessionId":session,"params":{}});
    let mut transport = ScriptedTransport::new()
        .push_inbound(dom("Page.javascriptDialogOpening", "S"))
        .push_inbound(dom("DOM.attributeModified", "other"))
        .push_inbound(dom("DOM.shadowRootPushed", "S"));
    for _ in 0..3_000 {
        transport = transport.push_inbound(dom("DOM.attributeModified", "S"));
    }
    let mut connection = CdpConnection::new(transport.boxed());
    connection.set_answer_dialogs(false);
    connection.watch_binding_sessions("mirror", "S", "world");
    connection
        .poll_pending(Deadline::after(1_000).unwrap())
        .unwrap();
    assert_eq!(connection.dropped_event_count(), 0);
    let events = connection.take_events();
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].method, "Page.javascriptDialogOpening");
    assert_eq!(events[1].session_id.as_deref(), Some("other"));
    assert!(
        matches!(connection.take_binding_events("mirror").as_slice(),
        [BindingEvent::Lifecycle(event)] if event.method == "DOM.shadowRootPushed")
    );
}

#[test]
fn large_child_node_notifications_remain_available_on_unwatched_sessions() {
    let event = |session| {
        json!({
            "method":"DOM.setChildNodes", "sessionId":session,
            "params":{"nodes":[{"nodeValue":"x".repeat(70_000)}]}
        })
    };
    let transport = ScriptedTransport::new()
        .push_inbound(event("S"))
        .push_inbound(event("other"));
    let mut connection = CdpConnection::new(transport.boxed());
    connection.watch_binding_sessions("mirror", "S", "world");
    connection
        .poll_pending(Deadline::after(1_000).unwrap())
        .unwrap();
    let events = connection.take_events();
    assert!(matches!(events.as_slice(), [event]
        if event.session_id.as_deref() == Some("other")
            && event.params["nodes"][0]["nodeValue"].as_str().unwrap().len() == 70_000));
    assert!(connection.take_binding_events("mirror").is_empty());
}
