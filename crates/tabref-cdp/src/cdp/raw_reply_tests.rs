use super::*;

#[test]
fn only_opted_in_raw_waiters_receive_small_replies_nested_too_deeply() {
    let payload = json!({ "value": nested(300) });
    let transport = ScriptedTransport::new()
        .expect("Accessibility.getFullAXTree", payload.clone())
        .expect("DOM.describeNode", payload);
    let mut conn = CdpConnection::new(transport.boxed());
    let legacy = conn
        .send_raw(
            "Accessibility.getFullAXTree",
            json!({}),
            Some("S"),
            deadline(),
        )
        .unwrap();
    let deep = conn
        .send_raw_deep("DOM.describeNode", json!({}), Some("S"), deadline())
        .unwrap();

    let error = conn.reply(legacy, deadline()).unwrap_err();
    assert_eq!(error.details.unwrap()["kind"], "cdp_reply_unreadable");
    let reply = conn.reply(deep, deadline()).unwrap();
    let text = reply.as_str().unwrap();
    assert!(text.len() < 64 * 1024);
    assert!(serde_json::from_str::<serde_json::Value>(text).is_err());
}
