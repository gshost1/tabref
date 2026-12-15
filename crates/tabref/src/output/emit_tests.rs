use serde_json::json;
use tabref_core::{AppError, ErrorCode};

use super::{error_text, warnings_text};

#[test]
fn an_error_reads_code_kind_message_detail_and_hint() {
    let error = AppError::new(ErrorCode::ActionFailed, "Another element covers it")
        .with_details(json!({ "kind": "cdp_click_intercepted" }))
        .with_platform_detail("hit 12")
        .with_suggestion("Close the overlay");
    assert_eq!(
        error_text(&error),
        "error ACTION_FAILED (cdp_click_intercepted): Another element covers it\n\
         detail: hit 12\nhint: Close the overlay"
    );
}

#[test]
fn warnings_trail_the_error_line_and_format_cleanly_for_stderr() {
    let error = AppError::new(ErrorCode::ActionFailed, "Another element covers it").with_details(
        json!({ "kind": "cdp_click_intercepted", "warnings": ["your logged-in ego lite"] }),
    );
    assert_eq!(
        error_text(&error),
        "error ACTION_FAILED (cdp_click_intercepted): Another element covers it\n\
         warning: your logged-in ego lite"
    );
    assert_eq!(
        warnings_text(Some(&json!({ "warnings": ["your logged-in ego lite"] }))),
        "warning: your logged-in ego lite\n"
    );
}

#[test]
fn a_bare_error_is_one_line() {
    assert_eq!(
        error_text(&AppError::internal("boom")),
        "error INTERNAL: boom"
    );
}
