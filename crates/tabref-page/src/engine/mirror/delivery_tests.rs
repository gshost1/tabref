use serde_json::json;
use tabref_core::{AppError, ErrorCode};

use super::keeps_delivery;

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
        AppError::timeout("read timed out"),
    ] {
        assert!(keeps_delivery(&error, false, false), "{error:?}");
        assert!(!keeps_delivery(&error, true, true), "{error:?}");
    }
    let frame = protocol("Frame is detached.");
    assert!(keeps_delivery(&frame, false, true));
    assert!(!keeps_delivery(&frame, false, false));
    assert!(!keeps_delivery(&frame, true, true));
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
        assert!(!keeps_delivery(&error, false, false), "{error:?}");
        assert!(!keeps_delivery(&error, false, true), "{error:?}");
    }
}
