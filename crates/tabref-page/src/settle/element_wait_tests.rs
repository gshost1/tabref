use serde_json::json;
use tabref_core::{DeliverySemantics, ErrorCode};

use super::{read_script_failed, shown_state};
use crate::HIDDEN_VALUE;

#[test]
fn a_script_exception_in_a_wait_was_not_delivered() {
    let error = read_script_failed(&json!({
        "text": "Uncaught",
        "exception": { "description": "TypeError: boom" },
    }));
    assert_eq!(error.code, ErrorCode::ActionFailed);
    assert_eq!(error.disposition, DeliverySemantics::not_delivered());
    assert_eq!(error.platform_detail.as_deref(), Some("TypeError: boom"));
}

#[test]
fn a_password_value_state_is_hidden_and_other_states_are_kept() {
    assert_eq!(
        shown_state(r#"value "hunter2""#, true),
        format!("value \"{HIDDEN_VALUE}\"")
    );
    assert_eq!(shown_state(r#"value """#, true), r#"value """#);
    assert_eq!(shown_state(r#"value "alice""#, false), r#"value "alice""#);
    assert_eq!(shown_state("enabled", true), "enabled");
    assert_eq!(shown_state("gone", true), "gone");
}
