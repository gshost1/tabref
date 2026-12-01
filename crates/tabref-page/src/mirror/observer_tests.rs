use serde_json::{Value, json};
use tabref_cdp::ScriptedTransport;

use super::{AppError, CdpConnection, Deadline, FrameWorld, Mirror, MirrorEventKind};
use crate::mirror::wire::Message;

#[test]
fn install_ready_batch_is_returned_without_reprobing() {
    let mut mirror = Mirror::new();
    let world = FrameWorld {
        session_id: "S".into(),
        frame_id: "F".into(),
        context_id: 1,
    };
    mirror.frames.insert(world.frame_id.clone(), world.clone());
    let message: Message = serde_json::from_value(json!({
        "t":"batch","v":1,"doc":"doc","seq":1,"url":"about:blank",
        "records":[{"t":"children","target":0,"prev":null,"removed":[],
            "added":[{"root":1,"nodes":[{"id":1,"k":"el"}]}]}]
    }))
    .unwrap();
    let kind = mirror
        .sequences
        .entry(world.frame_id.clone())
        .or_default()
        .accept(Message::Resync(crate::mirror::Resync {
            doc: "doc".into(),
            seq: 0,
            reason: "fixture".into(),
        }));
    assert!(matches!(kind, MirrorEventKind::Resync(_)));
    let kind = mirror
        .sequences
        .get_mut(&world.frame_id)
        .unwrap()
        .accept(message);
    assert!(matches!(kind, MirrorEventKind::Batch(_)));
    mirror.ready.push(world.event(kind));
    let mut conn = CdpConnection::new(ScriptedTransport::new().boxed());
    let events = mirror
        .pump(&mut conn, Deadline::after(1_000).unwrap())
        .unwrap();
    assert!(
        matches!(events.as_slice(), [event] if matches!(event.kind, MirrorEventKind::Batch(_)))
    );
}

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
        .expect_error("Runtime.addBinding", -32601, "later reply also failed")
        .expect("DOM.enable", json!({}))
        .expect("DOM.getDocument", json!({"root":{"nodeType":9}}));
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

#[test]
fn unreadable_track_reply_signals_once_and_waits_for_a_real_invalidation() {
    let mut mirror = Mirror::new();
    let world = FrameWorld {
        session_id: "S".into(),
        frame_id: "F".into(),
        context_id: 1,
    };
    mirror.frames.insert(world.frame_id.clone(), world);
    let transport = ScriptedTransport::new()
        .push_inbound(json!({"method":"DOM.documentUpdated", "sessionId":"S"}))
        .expect("DOM.enable", json!({}))
        .expect("DOM.getDocument", json!({}))
        .expect("DOM.getDocument", json!({}))
        .expect("DOM.getDocument", json!({"root":{"nodeType":9}}));
    let mut conn = CdpConnection::new(transport.boxed());
    conn.watch_binding_sessions(mirror.binding_name(), "S", mirror.world_name());
    let deadline = Deadline::after(1_000).unwrap();
    let events = mirror.pump(&mut conn, deadline).unwrap();
    assert_eq!(events.len(), 2, "{events:?}");
    for (event, reason) in events
        .iter()
        .zip(["shadow_document_updated", "shadow_document_unreadable"])
    {
        assert_eq!(event.frame_id, "F");
        assert!(matches!(&event.kind, MirrorEventKind::ShadowCoverage(r) if r.reason == reason));
    }
    assert!(mirror.pump(&mut conn, deadline).unwrap().is_empty());
    assert!(mirror.shadow_retrack.is_empty());
    conn.call("DOM.getDocument", json!({"depth":0}), Some("S"), deadline)
        .unwrap();
    let events = mirror.pump(&mut conn, deadline).unwrap();
    assert!(matches!(events.as_slice(), [event] if
        matches!(&event.kind, MirrorEventKind::ShadowCoverage(r) if r.reason == "shadow_binding_invalidated")));
    assert!(!mirror.shadow_unreadable.contains("S"));
}

#[test]
fn enable_before_any_context_tracks_without_emitting_empty_frame_coverage() {
    let mut mirror = Mirror::new();
    let transport = ScriptedTransport::new()
        .expect("DOM.enable", json!({}))
        .expect("DOM.getDocument", json!({"root":{"nodeType":9}}));
    let mut conn = CdpConnection::new(transport.boxed());
    conn.watch_binding_sessions(mirror.binding_name(), "S", mirror.world_name());
    let deadline = Deadline::after(1_000).unwrap();
    conn.call("DOM.enable", json!({}), Some("S"), deadline)
        .unwrap();
    assert!(mirror.pump(&mut conn, deadline).unwrap().is_empty());
    assert!(mirror.shadow_retrack.is_empty());
}

#[test]
fn failed_dumps_signal_each_frame_even_when_retrack_coverage_is_throttled() {
    let mut mirror = Mirror::new();
    mirror.report_unreadable_shadow_reply("S");
    assert!(mirror.shadow_unreadable.is_empty());
    let worlds = ["main", "child"].map(|frame| FrameWorld {
        session_id: "S".to_owned(),
        frame_id: frame.to_owned(),
        context_id: 1,
    });
    for world in &worlds {
        mirror.frames.insert(world.frame_id.clone(), world.clone());
    }
    mirror.report_unreadable_shadow_reply("S");
    assert!(mirror.shadow_unreadable.contains("S"));
    assert_eq!(mirror.pending.len(), 2);
    mirror.pending.clear();
    let transport = (0..4).fold(ScriptedTransport::new(), |transport, _| {
        transport
            .expect("Runtime.evaluate", json!({"result":{"objectId":"object"}}))
            .expect("DOM.requestNode", json!({"nodeId":1}))
            .expect("DOM.requestChildNodes", json!({}))
            .expect_error("DOM.describeNode", -32000, "unreadable")
            .expect("Runtime.releaseObject", json!({}))
    });
    let mut conn = CdpConnection::new(transport.boxed());
    let sent = Deadline::after(1_000).unwrap();
    for world in worlds.iter().cycle().take(4) {
        let mut dump = serde_json::from_value(json!({
            "doc":world.frame_id, "seq":3, "url":"about:blank", "roots":[], "nodes":[], "nodes_left":0
        })).unwrap();
        mirror.remember_dump(world, &mut dump, &mut conn, sent);
        let events = std::mem::take(&mut mirror.pending);
        assert!(
            matches!(events.as_slice(), [event] if event.frame_id == world.frame_id &&
            matches!(&event.kind, MirrorEventKind::ShadowCoverage(r)
                if r.doc == dump.doc && r.seq == dump.seq && r.reason == "shadow_dump_unreadable"))
        );
    }
}

#[test]
fn frame_context_replacement_and_remove_reset_document_state() {
    let mut mirror = Mirror::new();
    let context = |id| tabref_cdp::CdpEvent {
        method: "Runtime.executionContextCreated".to_owned(),
        params: json!({"context":{"id":id,"auxData":{"frameId":"child"}}}),
        session_id: Some("S".to_owned()),
    };
    mirror.update_worlds(&context(1));
    for next in [Some(2), None] {
        mirror.sequences.entry("child".to_owned()).or_default();
        mirror.report_unreadable_shadow_reply("S");
        assert!(mirror.shadow_unreadable.contains("S"));
        if let Some(id) = next {
            mirror.update_worlds(&context(id));
        } else {
            mirror.update_worlds(&tabref_cdp::CdpEvent {
                method: "Page.frameDetached".to_owned(),
                params: json!({"frameId":"child","reason":"remove"}),
                session_id: Some("S".to_owned()),
            });
            mirror.update_worlds(&context(3));
        }
        assert!(!mirror.shadow_unreadable.contains("S"));
        assert!(!mirror.sequences.contains_key("child"));
    }
}
