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
fn large_child_node_notifications_remain_available_in_the_legacy_buffer() {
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
    assert_eq!(events.len(), 2);
    for (event, session) in events.iter().zip(["S", "other"]) {
        assert_eq!(event.session_id.as_deref(), Some(session));
        assert_eq!(
            event.params["nodes"][0]["nodeValue"]
                .as_str()
                .unwrap()
                .len(),
            70_000
        );
    }
    assert!(connection.take_binding_events("mirror").is_empty());
}
