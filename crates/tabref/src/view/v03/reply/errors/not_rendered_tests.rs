use serde_json::json;
use tabref_core::contract::{Refusal, RefusalCode};
use tabref_core::{AppError, ErrorCode};

use super::super::super::{error_json, render_error};
use super::super::{RefusalContext, display_target_refusal};
use super::tests::with_context;

#[test]
fn unrendered_node_does_not_expose_the_legacy_backend_id() {
    let refusal = Refusal {
        code: RefusalCode::CdpNodeNotRendered,
        details: json!({"kind": "cdp_node_not_rendered"}),
        candidates: Vec::new(),
        legacy: Some(
            AppError::new(
                ErrorCode::ActionFailed,
                "DOM node 21 has no rendered box to act on",
            )
            .with_suggestion(
                "The element may be hidden or detached from layout; refresh the snapshot",
            )
            .with_details(json!({"kind": "cdp_node_not_rendered", "backend_node_id": 21})),
        ),
    };
    with_context("Anchor", 21, |context| {
        let mut anchor = context.target.unwrap().clone();
        anchor.role = "link".into();
        for (target, message) in [
            (
                Some(&anchor),
                "[e21 link Anchor] has no rendered box to act on",
            ),
            (None, "that element has no rendered box to act on"),
        ] {
            let mut context = RefusalContext {
                model: context.model,
                target,
                refs: context.refs,
                fallback: None,
            };
            let display = display_target_refusal(&refusal, &mut context, true).unwrap();
            let reply = render_error(&display, &[], None, context.refs);
            assert_eq!(
                reply.text,
                format!("error cdp_node_not_rendered: {message}\nhint: tabref see\n")
            );
            let json = serde_json::to_value(error_json(
                "tabref do scroll e21",
                &reply,
                &display,
                None,
                target,
            ))
            .unwrap();
            assert_eq!(json["error"]["message"], message);
            assert_eq!(json["error"]["hint"], "tabref see");
            assert_eq!(json["error"]["details"], refusal.details);
        }
    });
}
