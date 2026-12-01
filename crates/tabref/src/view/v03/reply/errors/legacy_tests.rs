use std::collections::HashMap;

use serde_json::{Value, json};
use tabref_cdp::{CdpConnection, CdpTransport, PageSession};
use tabref_core::contract::{
    ActOptions, Action, Control, Deadline, Engine, EngineConfig, PageModel, Refusal, RefusalCode,
    Target,
};
use tabref_core::{AppError, ErrorCode};
use tabref_page::{Blocker, ElementToken, LegacyEngine, Unactionable, engine::control_id};

use super::super::super::{error_json, render_error};
use super::super::{RefBook, RefusalContext, display_refusal, display_target_refusal};

fn reply(code: RefusalCode, message: &str, hint: &str) -> (String, Value) {
    let refusal = Refusal {
        code,
        details: json!({ "message": message, "hint": hint }),
        candidates: Vec::new(),
        legacy: Some(AppError::new(ErrorCode::ActionFailed, message).with_suggestion(hint)),
    };
    let (text, json) = render(&refusal, "Save");
    let serialized = json.to_string();
    assert!(!text.contains('{'));
    for placeholder in ["{fresh}", "{ref}", "{subject}"] {
        assert!(!serialized.contains(placeholder));
    }
    (text, json)
}

fn render(refusal: &Refusal, target_name: &str) -> (String, Value) {
    with_context(target_name, 12, |context| {
        let display = display_refusal(refusal, context).unwrap();
        let reply = render_error(&display, &[], None, context.refs);
        let json = serde_json::to_value(error_json(
            "tabref do click e12",
            &reply,
            &display,
            None,
            context.target,
        ))
        .unwrap();
        (reply.text, json)
    })
}

pub(super) fn with_context<T>(
    target_name: &str,
    number: u32,
    render: impl FnOnce(&mut RefusalContext<'_>) -> T,
) -> T {
    let fixture: Value = serde_json::from_str(include_str!(
        "../../../../../tests/golden/0.3/reply/a11-stale-fresh.json"
    ))
    .unwrap();
    let model: PageModel = serde_json::from_value(fixture["look"]["model"].clone()).unwrap();
    let mut target: Control =
        serde_json::from_value(fixture["before"]["body"]["items"][0]["control"].clone()).unwrap();
    target.name = target_name.to_owned();
    let refs = HashMap::from([(target.id, number), (model.ref_order[0].id, 40)]);
    let mut refs = RefBook::memory(&model.tab, 41, HashMap::from([(model.tab.clone(), refs)]));
    render(&mut RefusalContext {
        model: &model,
        target: Some(&target),
        refs: &mut refs,
        fallback: None,
    })
}

#[test]
fn odd_target_kinds_use_the_engine_words_verbatim() {
    for kind in ["a locator", "that ref"] {
        let refusal = Refusal {
            code: RefusalCode::TargetKind,
            details: json!({"verb": "press", "target_kind": kind}),
            candidates: Vec::new(),
            legacy: Some(AppError::new(
                ErrorCode::InvalidArgs,
                "unexpected {ref}{fresh}",
            )),
        };
        let message = format!("press takes a control, not {kind}");
        with_context("Save", 12, |context| {
            context.target = None;
            let display = display_target_refusal(&refusal, context, kind == "that ref").unwrap();
            let reply = render_error(&display, &[], None, context.refs);
            let json = serde_json::to_value(error_json(
                "tabref do press Enter",
                &reply,
                &display,
                None,
                None,
            ))
            .unwrap();
            assert_eq!(reply.text, format!("error target_kind: {message}\n"));
            assert_eq!(json["error"]["message"], message);
            assert_eq!(json["error"]["details"]["target_kind"], kind);
            assert!(!json.to_string().contains("{ref}"));
        });
    }
}

#[test]
fn ambiguous_blocks_use_the_surface_kind_and_count_a_single_omission() {
    use tabref_core::contract::NodeId;

    let candidates = json!([
        {"id": 901, "kind": "list", "label": "Files"},
        {"id": 902, "kind": "table", "label": "Files"},
        {"id": 903, "kind": "list", "label": "Files"},
        {"id": 904, "kind": "table", "label": "Files"}
    ]);
    let refusal = Refusal {
        code: RefusalCode::LocateAmbiguous,
        details: json!({"kind": "block", "query": "Files", "count": 4, "candidates": candidates}),
        candidates: (901..905).map(NodeId).collect(),
        legacy: Some(
            AppError::new(ErrorCode::AmbiguousTarget, "Several blocks")
                .with_details(json!({"kind": "locate_ambiguous"})),
        ),
    };
    let (text, json) = render(&refusal, "Save");
    assert!(text.starts_with("error locate_ambiguous: 4 blocks are labelled \"Files\": [list Files], [table Files], [list Files], … 1 more\n"), "{text}");
    assert_eq!(json["error"]["details"]["kind"], "block");
    assert_eq!(
        json["error"]["details"]["candidates"],
        json!([
            {"kind": "list", "label": "Files"}, {"kind": "table", "label": "Files"},
            {"kind": "list", "label": "Files"}, {"kind": "table", "label": "Files"}
        ])
    );
    assert_eq!(
        refusal.legacy.as_ref().and_then(AppError::kind),
        Some("locate_ambiguous")
    );
}

#[test]
fn legacy_fresh_marker_is_removed_from_message_and_hint() {
    let (text, json) = reply(
        RefusalCode::CdpNotFocusable,
        "cannot take focus {fresh}",
        "{fresh}",
    );
    assert_eq!(text, "error cdp_not_focusable: cannot take focus\n");
    assert_eq!(json["error"]["details"]["message"], "cannot take focus");
}

#[test]
fn legacy_ref_marker_uses_the_surface_ref_not_a_snapshot_ref() {
    let (text, json) = reply(
        RefusalCode::CdpNotFocusable,
        "{ref} cannot take focus",
        "try {ref} after tabref snap",
    );
    assert_eq!(
        text,
        "error cdp_not_focusable: e12 cannot take focus\nhint: try e12 after tabref see\n"
    );
    assert_eq!(json["error"]["message"], "e12 cannot take focus");
}

#[test]
fn legacy_subject_marker_uses_the_control_token() {
    let (text, json) = reply(
        RefusalCode::CdpNotFocusable,
        "{subject} cannot take focus",
        "try {subject}",
    );
    assert_eq!(
        text,
        "error cdp_not_focusable: [e12 button Save] cannot take focus\nhint: try [e12 button Save]\n"
    );
    assert_eq!(
        json["error"]["message"],
        "[e12 button Save] cannot take focus"
    );
}

#[test]
fn stale_ref_uses_the_surface_stable_key_match_instead_of_legacy_text() {
    let (text, _) = reply(
        RefusalCode::StaleRef,
        "{ref} left the page {fresh}",
        "try {subject}",
    );
    assert_eq!(
        text,
        "error stale_ref: e12 is gone (was [e12 button Save])\nhint: fresh: [e40 button Save]\n"
    );
}

#[test]
fn subject_expansion_preserves_literal_placeholders_in_control_names() {
    let template = "{subject} ({ref}) cannot take focus{fresh}";
    let refusal = Refusal {
        code: RefusalCode::CdpNotFocusable,
        details: json!({ "message": template }),
        candidates: Vec::new(),
        legacy: Some(AppError::new(ErrorCode::ActionFailed, template)),
    };
    for (name, expected) in [
        (
            "a {ref} b",
            "[e12 button a {ref} b] (e12) cannot take focus",
        ),
        (
            "a {fresh} b",
            "[e12 button a {fresh} b] (e12) cannot take focus",
        ),
    ] {
        let (text, json) = render(&refusal, name);
        assert_eq!(text, format!("error cdp_not_focusable: {expected}\n"));
        assert_eq!(json["error"]["message"], expected);
        assert_eq!(json["error"]["details"]["message"], expected);
    }
}

#[test]
fn stale_ref_does_not_require_a_legacy_fresh_marker() {
    let legacy = AppError::stale_ref("{ref}");
    assert_eq!(legacy.message, "{ref} is not in its snapshot");
    let refusal = Refusal {
        code: RefusalCode::StaleRef,
        details: Value::Null,
        candidates: Vec::new(),
        legacy: Some(legacy),
    };
    let (text, json) = render(&refusal, "Save");
    assert_eq!(
        text,
        "error stale_ref: e12 is gone (was [e12 button Save])\nhint: fresh: [e40 button Save]\n"
    );
    assert_eq!(json["error"]["hint"], "fresh: [e40 button Save]");
    assert!(!json.to_string().contains("{ref}"));
}

#[test]
fn bound_target_id_refusals_consume_engine_placeholders() {
    for (identity, code, engine_message, legacy_rendered, rendered) in [
        (
            json!({"result":{"nodes":[{
                "nodeId":"1", "backendDOMNodeId":9, "ignored":false,
                "role":{"type":"role","value":"button"},
                "name":{"type":"computedString","value":"Delete"}
            }]}}),
            RefusalCode::StaleRef,
            "{ref} changed since its snapshot{fresh}",
            "e4 changed since its snapshot",
            "error stale_ref: e12 is gone (was [e12 button Save])\nhint: fresh: [e40 button Save]\n",
        ),
        (
            json!({"error":{"code":-32000,"message":"No node with given id found"}}),
            RefusalCode::CdpNodeGone,
            "DOM node 9 no longer exists in target T{fresh}",
            "DOM node 9 no longer exists in target T",
            "error cdp_node_gone: e12 is gone (was [e12 button Save])\nhint: fresh: [e40 button Save]\n",
        ),
    ] {
        let mut connection = CdpConnection::new(Box::new(IdentityTransport {
            identity,
            reply: None,
        }));
        let mut engine = LegacyEngine::new(&mut connection, EngineConfig::default(), None);
        let tab = "T".to_owned();
        engine.adopt_session(
            &tab,
            PageSession {
                target_id: tab.clone(),
                session_id: "S".into(),
            },
        );
        let token = ElementToken::parse("cdp:T:F:L:9").unwrap();
        let id = control_id(&token);
        engine.bind_snapshot(&tab, vec![(token, "button".into(), Some("Save".into()))]);
        let refusal = engine
            .act(
                &tab,
                Target::Id(id),
                Action::Click { count: 1 },
                ActOptions::default(),
                Deadline::after(1_000).unwrap(),
            )
            .unwrap_err();
        assert_eq!(refusal.code, code);
        let legacy = refusal.legacy.as_ref().unwrap();
        assert_eq!(legacy.message, engine_message);
        with_context("Save", 4, |context| {
            assert_eq!(super::display(legacy, context).message, legacy_rendered);
        });
        let (text, json) = render(&refusal, "Save");
        assert_eq!(text, rendered);
        for marker in ["{ref}", "{subject}", "{fresh}", "@s1:e"] {
            assert!(!json.to_string().contains(marker));
        }
    }
}

struct IdentityTransport {
    identity: Value,
    reply: Option<String>,
}

impl CdpTransport for IdentityTransport {
    fn send_text(&mut self, text: &str, _: Deadline) -> Result<(), AppError> {
        let request: Value = serde_json::from_str(text)?;
        let mut reply = match request["method"].as_str() {
            Some("Page.getFrameTree") => {
                json!({"result":{"frameTree":{"frame":{"id":"F","loaderId":"L"}}}})
            }
            Some("Accessibility.getPartialAXTree") => self.identity.take(),
            _ => panic!("unexpected CDP request: {request}"),
        };
        reply["id"] = request["id"].clone();
        reply["sessionId"] = request["sessionId"].clone();
        self.reply = Some(reply.to_string());
        Ok(())
    }

    fn receive_text(&mut self, _: Deadline) -> Result<String, AppError> {
        Ok(self.reply.take().expect("pending CDP reply"))
    }
}

#[test]
fn legacy_hidden_subject_uses_the_surface_control() {
    let legacy = Unactionable {
        blocker: Blocker::Hidden,
        detail: "display:none".into(),
        waited_ms: 100,
    }
    .error("{subject}");
    assert!(legacy.message.starts_with("{subject} is hidden"));
    with_context("Save", 12, |context| {
        assert_eq!(
            super::display(&legacy, context).message,
            "[e12 button Save] is hidden (display:none); open the section, tab or menu that holds it first"
        );
    });
    let refusal = Refusal {
        code: RefusalCode::ElementHidden,
        details: legacy.details.clone().unwrap(),
        candidates: Vec::new(),
        legacy: Some(legacy),
    };
    let (text, json) = render(&refusal, "Save");
    assert_eq!(
        text,
        "error element_hidden: [e12 button Save] is not visible\nhint: tabref do scroll e12\n"
    );
    assert!(!json.to_string().contains("{subject}"));
}

#[test]
fn locator_refusal_and_page_details_keep_literal_placeholders() {
    let name = "Locked {ref} {fresh} {subject}";
    let literal = format!("button \"{name}\" is disabled");
    let refusal = Refusal {
        code: RefusalCode::ElementDisabled,
        details: json!({ "closest": [name], "captured": name, "live": {"name":name} }),
        candidates: Vec::new(),
        legacy: Some(AppError::new(ErrorCode::ActionFailed, &literal)),
    };
    with_context(name, 12, |context| {
        context.target = None;
        let mut refusal = refusal;
        refusal.code = RefusalCode::CdpNotFocusable;
        let display = display_target_refusal(&refusal, context, false).unwrap();
        let reply = render_error(&display, &[], None, context.refs);
        let json =
            serde_json::to_value(error_json("tabref do click", &reply, &display, None, None))
                .unwrap();
        assert!(reply.text.contains(&literal));
        assert_eq!(json["error"]["message"], literal);
        assert_eq!(json["error"]["details"], refusal.details);
        refusal.legacy.as_mut().unwrap().message = "{ref} failed{fresh}".into();
        let by_id = display_target_refusal(&refusal, context, true).unwrap();
        assert_eq!(by_id.text.message, "the target failed");
        assert_eq!(by_id.details, refusal.details);
    });
}

#[test]
fn only_id_templates_expand_and_never_rescan_literal_control_names() {
    let template = "{subject} ({ref}) failed{fresh}";
    let mut refusal = Refusal {
        code: RefusalCode::CdpNotFocusable,
        details: json!({"message": template}),
        candidates: Vec::new(),
        legacy: Some(AppError::new(ErrorCode::ActionFailed, template)),
    };
    with_context("a {ref} b", 12, |context| {
        let id = display_target_refusal(&refusal, context, true).unwrap();
        assert_eq!(id.text.message, "[e12 button a {ref} b] (e12) failed");
        assert_eq!(id.details["message"], id.text.message);
        refusal.legacy.as_mut().unwrap().message = "button a {ref} b failed".into();
        let locator = display_target_refusal(&refusal, context, false).unwrap();
        assert_eq!(locator.text.message, "button a {ref} b failed");
    });
}
