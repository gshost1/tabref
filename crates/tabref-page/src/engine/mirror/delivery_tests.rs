use serde_json::json;
use tabref_cdp::{CdpConnection, ScriptedTransport, is_timeout};
use tabref_core::{AppError, Deadline, ErrorCode, contract::EngineConfig};

use super::{MirrorEngine, read_can_keep_delivery};

fn protocol(message: &str) -> AppError {
    AppError::new(ErrorCode::ActionFailed, "DevTools rejected a read")
        .with_platform_detail(message)
        .with_details(json!({"kind": "cdp_protocol_error"}))
}

#[test]
fn only_known_transient_read_errors_keep_delivery() {
    for error in [
        AppError::stale_ref("e1"),
        protocol("No node with given id found"),
        protocol("Cannot find context with specified id"),
        protocol("Execution context was destroyed."),
        protocol("Inspected target navigated or closed"),
    ] {
        assert!(read_can_keep_delivery(&error, false, false), "{error:?}");
        assert!(!read_can_keep_delivery(&error, true, true), "{error:?}");
    }
    let frame = protocol("Frame is detached.");
    assert!(read_can_keep_delivery(&frame, false, true));
    assert!(!read_can_keep_delivery(&frame, false, false));
    assert!(!read_can_keep_delivery(&frame, true, true));
}

#[test]
fn lost_and_unclassified_reads_make_delivery_uncertain_even_during_child_navigation() {
    for error in [
        tabref_cdp::target_gone("mirror sync", "page session detached"),
        AppError::new(ErrorCode::WindowNotFound, "tab closed"),
        tabref_cdp::transport_closed("connection closed"),
        tabref_cdp::transport_failed("receive", "connection failed"),
        AppError::internal("cannot resolve the result token"),
        protocol("Object couldn't be returned by value"),
        AppError::internal("Frame is detached."),
    ] {
        assert!(!read_can_keep_delivery(&error, false, false), "{error:?}");
        assert!(!read_can_keep_delivery(&error, false, true), "{error:?}");
    }
}

#[test]
fn a_timed_out_read_only_keeps_delivery_if_the_browser_responds() {
    for responds in [true, false] {
        let transport = ScriptedTransport::new().expect_silence("Runtime.evaluate");
        let transport = if responds {
            transport.expect("Browser.getVersion", json!({"product": "Chrome/144"}))
        } else {
            transport.expect_silence("Browser.getVersion")
        };
        let mut mirror = MirrorEngine::new(
            CdpConnection::new(transport.boxed()),
            EngineConfig::default(),
        );
        let deadline = Deadline::after(1_000).unwrap();
        let error = mirror
            .connection()
            .call("Runtime.evaluate", json!({}), Some("page"), deadline)
            .unwrap_err();
        assert!(is_timeout(&error));
        assert_eq!(mirror.keeps_delivery(&error, false, deadline), responds);
    }
}

#[test]
fn an_expired_action_deadline_leaves_no_time_to_probe() {
    let mut mirror = MirrorEngine::new(
        CdpConnection::new(ScriptedTransport::new().boxed()),
        EngineConfig::default(),
    );
    let deadline = Deadline::after(0).unwrap();
    assert!(!mirror.keeps_delivery(&deadline.timeout_error(), false, deadline));
}
