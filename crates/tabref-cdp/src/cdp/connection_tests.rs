use serde_json::json;
use tabref_core::{Deadline, ErrorCode};

use super::CdpConnection;
use crate::ScriptedTransport;
use crate::cdp::protocol_error::is_protocol_error;

fn deadline() -> Deadline {
    Deadline::after(1_000).unwrap()
}

#[test]
fn ids_are_monotonic_and_session_is_flattened_into_the_request() {
    let transport = ScriptedTransport::new()
        .expect("Browser.getVersion", json!({ "product": "Chrome/144" }))
        .expect("DOM.focus", json!({}));
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());

    let version = connection
        .call("Browser.getVersion", json!({}), None, deadline())
        .unwrap();
    connection
        .call(
            "DOM.focus",
            json!({ "backendNodeId": 4 }),
            Some("S1"),
            deadline(),
        )
        .unwrap();

    assert_eq!(version["product"], "Chrome/144");
    let sent = sent.lock().unwrap();
    assert_eq!(sent[0]["id"], 1);
    assert!(sent[0].get("sessionId").is_none());
    assert_eq!(sent[1]["id"], 2);
    assert_eq!(sent[1]["sessionId"], "S1");
    assert_eq!(sent[1]["params"]["backendNodeId"], 4);
}

#[test]
fn events_received_while_waiting_are_buffered_in_order() {
    let transport = ScriptedTransport::new().expect_with_events(
        "Page.navigate",
        vec![
            json!({ "method": "Page.frameStartedLoading", "params": { "frameId": "F" }, "sessionId": "S" }),
            json!({ "method": "Page.loadEventFired", "params": {}, "sessionId": "S" }),
        ],
        json!({ "result": { "frameId": "F" } }),
    );
    let mut connection = CdpConnection::new(transport.boxed());

    connection
        .call(
            "Page.navigate",
            json!({ "url": "about:blank" }),
            Some("S"),
            deadline(),
        )
        .unwrap();
    let load = connection
        .wait_for_event(|event| event.method == "Page.loadEventFired", deadline())
        .unwrap();

    assert_eq!(load.session_id.as_deref(), Some("S"));
    let rest = connection.take_events();
    assert_eq!(rest.len(), 1);
    assert_eq!(rest[0].method, "Page.frameStartedLoading");
}

#[test]
fn stale_replies_from_an_abandoned_request_are_skipped() {
    let transport = ScriptedTransport::new()
        .push_inbound(json!({ "id": 99, "result": { "stale": true } }))
        .expect("Target.getTargets", json!({ "targetInfos": [] }));
    let mut connection = CdpConnection::new(transport.boxed());

    let result = connection
        .call("Target.getTargets", json!({}), None, deadline())
        .unwrap();

    assert_eq!(result, json!({ "targetInfos": [] }));
}

#[test]
fn cdp_error_maps_to_adapter_error_with_platform_detail() {
    let transport = ScriptedTransport::new()
        .expect_error("DOM.resolveNode", -32000, "No node with given id found")
        .expect_error("Nope.method", -32601, "'Nope.method' wasn't found");
    let mut connection = CdpConnection::new(transport.boxed());

    let error = connection
        .call("DOM.resolveNode", json!({}), Some("S"), deadline())
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::ActionFailed);
    assert_eq!(
        error.platform_detail.as_deref(),
        Some("No node with given id found")
    );
    assert!(is_protocol_error(&error));
    assert_eq!(error.details.as_ref().unwrap()["cdp_code"], -32000);

    let missing = connection
        .call("Nope.method", json!({}), None, deadline())
        .unwrap_err();
    assert_eq!(missing.code, ErrorCode::ActionNotSupported);
}

#[test]
fn the_event_buffer_is_bounded_and_counts_drops() {
    let events = (0..1030)
        .map(|index| json!({ "method": "Network.dataReceived", "params": { "n": index } }))
        .collect();
    let transport = ScriptedTransport::new().expect_with_events(
        "Runtime.runIfWaitingForDebugger",
        events,
        json!({ "result": {} }),
    );
    let mut connection = CdpConnection::new(transport.boxed());

    connection
        .call(
            "Runtime.runIfWaitingForDebugger",
            json!({}),
            None,
            deadline(),
        )
        .unwrap();

    assert_eq!(connection.dropped_event_count(), 6);
    let kept = connection.take_events();
    assert_eq!(kept.len(), 1024);
    assert_eq!(kept[0].params["n"], 6);
}

#[test]
fn a_silent_transport_surfaces_a_timeout() {
    let mut connection = CdpConnection::new(ScriptedTransport::new().boxed());

    let error = connection.wait_for_event(|_| true, deadline()).unwrap_err();

    assert_eq!(error.code, ErrorCode::Timeout);
}

fn nested(depth: usize) -> serde_json::Value {
    let mut value = json!(1);
    for _ in 0..depth {
        value = json!([value]);
    }
    value
}

#[test]
fn a_deeply_nested_event_is_skipped_without_failing_the_pending_call() {
    let transport = ScriptedTransport::new().expect_with_events(
        "Page.getFrameTree",
        vec![json!({ "method": "Page.frameNavigated", "params": { "deep": nested(300) } })],
        json!({ "result": { "frameTree": {} } }),
    );
    let mut connection = CdpConnection::new(transport.boxed());

    let reply = connection
        .call("Page.getFrameTree", json!({}), Some("S"), deadline())
        .unwrap();

    assert_eq!(reply, json!({ "frameTree": {} }));
}

#[test]
fn a_reply_too_deep_to_parse_fails_only_its_own_call() {
    let transport = ScriptedTransport::new()
        .expect_with_events(
            "Runtime.callFunctionOn",
            Vec::new(),
            json!({ "result": { "value": nested(300) } }),
        )
        .expect("Browser.getVersion", json!({ "product": "Chrome/144" }));
    let mut connection = CdpConnection::new(transport.boxed());

    let error = connection
        .call("Runtime.callFunctionOn", json!({}), Some("S"), deadline())
        .unwrap_err();
    let version = connection
        .call("Browser.getVersion", json!({}), None, deadline())
        .unwrap();

    assert_eq!(error.details.unwrap()["kind"], "cdp_reply_unreadable");
    assert_eq!(version["product"], "Chrome/144");
}

#[test]
fn a_session_detached_while_awaiting_a_reply_fails_as_target_gone_and_stays_gone() {
    let transport = ScriptedTransport::new().expect_with_events(
        "Page.getFrameTree",
        vec![json!({ "method": "Target.detachedFromTarget",
            "params": { "sessionId": "S", "targetId": "T" } })],
        serde_json::Value::Null,
    );
    let mut connection = CdpConnection::new(transport.boxed());

    let first = connection
        .call("Page.getFrameTree", json!({}), Some("S"), deadline())
        .unwrap_err();
    let second = connection
        .call("DOM.resolveNode", json!({}), Some("S"), deadline())
        .unwrap_err();

    assert_eq!(first.code, ErrorCode::WindowNotFound);
    assert_eq!(first.details.unwrap()["kind"], "cdp_target_gone");
    assert_eq!(second.code, ErrorCode::WindowNotFound);
}

#[test]
fn a_dialog_that_opens_while_a_click_waits_is_accepted_and_stays_buffered() {
    let transport = ScriptedTransport::new()
        .expect_with_events(
            "Input.dispatchMouseEvent",
            vec![json!({ "method": "Page.javascriptDialogOpening",
                "params": { "type": "prompt", "message": "Name?", "defaultPrompt": "Ada" },
                "sessionId": "S" })],
            serde_json::Value::Null,
        )
        .expect_with_events(
            "Page.handleJavaScriptDialog",
            vec![json!({ "id": 1, "result": {}, "sessionId": "S" })],
            serde_json::Value::Null,
        );
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());

    connection
        .call("Input.dispatchMouseEvent", json!({}), Some("S"), deadline())
        .unwrap();

    let sent = sent.lock().unwrap();
    assert_eq!(sent[1]["method"], "Page.handleJavaScriptDialog");
    assert_eq!(sent[1]["sessionId"], "S");
    assert_eq!(sent[1]["params"]["promptText"], "Ada");
    let dialogs = connection.drain_events(|event| event.method == "Page.javascriptDialogOpening");
    assert_eq!(dialogs.len(), 1);
}

#[test]
fn pipelined_requests_are_collected_in_any_order() {
    let transport = ScriptedTransport::new()
        .expect("Page.getFrameTree", json!({ "frameTree": 1 }))
        .expect("DOMSnapshot.captureSnapshot", json!({ "documents": 2 }));
    let mut connection = CdpConnection::new(transport.boxed());

    let tree = connection
        .send("Page.getFrameTree", json!({}), Some("S"), deadline())
        .unwrap();
    let dom = connection
        .send(
            "DOMSnapshot.captureSnapshot",
            json!({}),
            Some("S"),
            deadline(),
        )
        .unwrap();

    assert_eq!(connection.reply(dom, deadline()).unwrap()["documents"], 2);
    let (id, outcome) = connection.next_reply(&[tree], deadline()).unwrap();
    assert_eq!(id, tree);
    assert_eq!(outcome.unwrap()["frameTree"], 1);
}

#[test]
fn a_repeated_enable_on_the_same_session_is_answered_without_the_browser() {
    let transport = ScriptedTransport::new()
        .expect("Page.enable", json!({}))
        .expect("Page.enable", json!({}));
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());

    for session in ["S", "S", "S", "T"] {
        connection
            .call("Page.enable", json!({}), Some(session), deadline())
            .unwrap();
    }

    let sent = sent.lock().unwrap();
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[1]["sessionId"], "T");
}

#[test]
fn pending_frames_are_polled_into_the_event_buffer_and_detaches_recorded() {
    let transport = ScriptedTransport::new()
        .push_inbound(json!({ "method": "Page.frameNavigated", "params": {}, "sessionId": "S" }))
        .push_inbound(json!({ "method": "Target.detachedFromTarget",
            "params": { "sessionId": "S" } }));
    let mut connection = CdpConnection::new(transport.boxed());

    connection.poll_pending(deadline()).unwrap();

    assert!(connection.is_session_detached("S"));
    assert_eq!(connection.take_events().len(), 2);
    assert!(!connection.is_closed());
}

#[test]
fn a_timeout_leaves_the_connection_usable() {
    let transport = ScriptedTransport::new().expect_silence("Page.navigate");
    let mut connection = CdpConnection::new(transport.boxed());
    let error = connection
        .call("Page.navigate", json!({}), Some("S"), deadline())
        .unwrap_err();
    assert_eq!(error.code, ErrorCode::Timeout);
    assert!(!connection.is_closed());
}

#[test]
fn a_raw_reply_is_its_whole_frame_text_small_or_large_and_errors_stay_errors() {
    let big = "x".repeat(100 * 1024);
    let transport = ScriptedTransport::new()
        .expect("Accessibility.getFullAXTree", json!({ "nodes": [] }))
        .expect("Accessibility.getFullAXTree", json!({ "nodes": [big] }))
        .expect_error("Accessibility.getFullAXTree", -32000, "No frame");
    let mut connection = CdpConnection::new(transport.boxed());

    let mut texts = Vec::new();
    for _ in 0..2 {
        let id = connection
            .send_raw(
                "Accessibility.getFullAXTree",
                json!({}),
                Some("S"),
                deadline(),
            )
            .unwrap();
        texts.push(connection.reply(id, deadline()).unwrap());
    }
    let failed = connection
        .send_raw(
            "Accessibility.getFullAXTree",
            json!({}),
            Some("S"),
            deadline(),
        )
        .unwrap();

    let small: serde_json::Value = serde_json::from_str(texts[0].as_str().unwrap()).unwrap();
    assert_eq!(small["result"], json!({ "nodes": [] }));
    assert!(texts[1].as_str().unwrap().len() > 100 * 1024);
    let error = connection.reply(failed, deadline()).unwrap_err();
    assert!(is_protocol_error(&error));
}

#[test]
fn a_cancelled_caller_stops_waiting_and_sends_nothing_more() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::{Duration, Instant};

    let transport = ScriptedTransport::new().expect_silence("Runtime.evaluate");
    let mut connection = CdpConnection::new(transport.boxed());
    let cancel = Arc::new(AtomicBool::new(false));
    connection.set_cancel(Some(Arc::clone(&cancel)));
    let trigger = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(100));
        cancel.store(true, Ordering::SeqCst);
    });
    let started = Instant::now();

    let error = connection
        .call(
            "Runtime.evaluate",
            json!({}),
            Some("S"),
            Deadline::after(5_000).unwrap(),
        )
        .unwrap_err();
    trigger.join().unwrap();

    assert_eq!(error.details.as_ref().unwrap()["kind"], "cancelled");
    assert!(started.elapsed() < Duration::from_millis(1_000));
    let again = connection
        .call("DOM.focus", json!({}), Some("S"), deadline())
        .unwrap_err();
    assert_eq!(again.details.unwrap()["kind"], "cancelled");
    assert!(!connection.is_closed());
}

#[path = "raw_reply_tests.rs"]
mod raw_reply_tests;
