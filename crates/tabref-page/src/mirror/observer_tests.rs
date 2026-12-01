use serde_json::{Value, json};
use tabref_cdp::ScriptedTransport;

use super::{AppError, CdpConnection, Deadline, Mirror, MirrorEventKind};

#[test]
fn child_install_error_preserves_later_lifecycle_and_calls() {
    let mut mirror = Mirror::new();
    let created = |id, frame| {
        json!({
            "sessionId":"root", "method":"Runtime.executionContextCreated",
            "params":{"context":{"id":id, "name":mirror.world_name(), "auxData":{"frameId":frame}}}
        })
    };
    let call = |session: Option<&str>, context, payload: Value| {
        json!({
            "sessionId":session, "method":"Runtime.bindingCalled",
            "params":{"name":mirror.binding_name(), "executionContextId":context, "payload":payload.to_string()}
        })
    };
    let hello = |doc| json!({"t":"hello", "v":1, "doc":doc, "seq":0, "url":"about:blank"});
    let transport = ScriptedTransport::new()
        .push_inbound(created(1, "root"))
        .push_inbound(call(Some("root"), 1, hello("one")))
        .push_inbound(json!({
            "sessionId":"root", "method":"Target.attachedToTarget",
            "params":{"sessionId":"child", "targetInfo":{"type":"iframe", "targetId":"child-frame"}}
        }))
        .push_inbound(created(2, "later-frame"))
        .push_inbound(call(Some("root"), 2, hello("two")))
        .push_inbound(call(
            Some("root"),
            2,
            json!({"t":"batch","doc":"two","seq":1,"records":null}),
        ))
        .push_inbound(call(
            Some("root"),
            2,
            json!({"t":"batch","v":1,"doc":"two","seq":2,"url":"about:blank","records":[]}),
        ))
        .push_inbound(call(Some("unknown"), 3, hello("three")))
        .push_inbound(call(None, 4, hello("four")))
        .expect_error("Page.enable", -32601, "child enable failed")
        .expect("Runtime.enable", json!({}))
        .expect("DOM.enable", json!({}))
        .expect_error("Runtime.addBinding", -32601, "later reply also failed");
    let mut conn = CdpConnection::new(transport.boxed());
    conn.watch_binding_sessions(mirror.binding_name(), "root", mirror.world_name());
    let deadline = Deadline::after(1_000).unwrap();
    let error: AppError = mirror.pump(&mut conn, deadline).unwrap_err();
    assert_eq!(
        error.platform_detail.as_deref(),
        Some("child enable failed")
    );
    let events = mirror.pump(&mut conn, deadline).unwrap();
    assert_eq!(events.len(), 7, "{events:?}");
    assert!(matches!(&events[0].kind, MirrorEventKind::Hello(_)));
    assert_eq!(events[1].frame_id, "child-frame");
    assert!(
        matches!(&events[1].kind, MirrorEventKind::Resync(r) if r.reason == "child_install_failed")
    );
    assert_eq!(events[2].frame_id, "later-frame");
    assert!(matches!(&events[2].kind, MirrorEventKind::Hello(_)));
    assert!(
        matches!(&events[3].kind, MirrorEventKind::Resync(r) if r.reason == "malformed_binding_payload" && r.seq == 1)
    );
    assert!(matches!(&events[4].kind, MirrorEventKind::Batch(b) if b.seq == 2));
    for event in &events[5..] {
        assert!(matches!(&event.kind, MirrorEventKind::Resync(r) if r.reason == "unknown_context"));
    }
}
