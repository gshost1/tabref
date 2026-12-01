use serde_json::json;
use tabref_core::contract::{Refusal, RefusalCode};
use tabref_core::{AppError, ErrorCode};

use super::tests::render;

#[test]
fn unrendered_node_does_not_expose_the_legacy_backend_id() {
    let hint = "The element may be hidden or detached from layout; refresh the snapshot";
    let refusal = Refusal {
        code: RefusalCode::CdpNodeNotRendered,
        details: json!({"kind": "cdp_node_not_rendered"}),
        candidates: Vec::new(),
        legacy: Some(
            AppError::new(
                ErrorCode::ActionFailed,
                "DOM node 21 has no rendered box to act on",
            )
            .with_suggestion(hint)
            .with_details(json!({"kind": "cdp_node_not_rendered", "backend_node_id": 21})),
        ),
    };
    let (text, json) = render(&refusal, "Anchor");
    assert_eq!(
        text,
        format!(
            "error cdp_node_not_rendered: The target has no rendered box to act on\nhint: {hint}\n"
        )
    );
    assert_eq!(
        json["error"]["message"],
        "The target has no rendered box to act on"
    );
    assert_eq!(json["error"]["hint"], hint);
    assert_eq!(json["error"]["details"], refusal.details);
}
