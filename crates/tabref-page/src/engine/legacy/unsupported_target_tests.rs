use super::action_tests::{engine_with_id, ready, start_watch};
use super::binding_tests::identity;
use crate::CdpConnection;
use crate::act::act_fixture::{deadline, proven, resolved, session};
use serde_json::json;
use tabref_cdp::ScriptedTransport;
use tabref_core::contract::{ActOptions, Action, Engine, NodeId, Refusal, RefusalCode, Target};
use tabref_core::{AppError, DeliverySemantics, ErrorCode};

fn address(role: &str) -> ScriptedTransport {
    let mut ax = identity("Target", false);
    ax["nodes"][0]["role"]["value"] = json!(role);
    proven(ScriptedTransport::new()).expect("Accessibility.getPartialAXTree", ax)
}

fn addressed_engine<'a>(connection: &'a mut CdpConnection, role: &str) -> super::LegacyEngine<'a> {
    let mut engine = engine_with_id(connection);
    engine
        .identities
        .entry(session().target_id)
        .or_default()
        .insert(NodeId(9), (role.into(), Some("Target".into())));
    engine
}

fn assert_wrong_element(
    result: &Refusal,
    verb: &str,
    kind: &str,
    expected: &str,
    legacy: &AppError,
) {
    assert_eq!(result.code, RefusalCode::TargetKind);
    assert_eq!(result.candidates, [NodeId(9)]);
    assert_eq!(
        result.details,
        json!({
            "kind": "target_kind",
            "verb": verb,
            "target_kind": kind,
            "expected": expected,
        })
    );
    assert_eq!(
        serde_json::to_vec(result.legacy.as_ref().unwrap()).unwrap(),
        serde_json::to_vec(legacy).unwrap()
    );
}

fn act_on_id(role: &str, action: Action, transport: ScriptedTransport) -> Refusal {
    let tab = session().target_id;
    let target = Target::Id(NodeId(9));
    let transport_for_address = address(role);
    let sent = transport_for_address.sent_log();
    let mut connection = CdpConnection::new(transport_for_address.boxed());
    assert_eq!(
        addressed_engine(&mut connection, role)
            .resolve(&tab, &target, Some(&action), deadline())
            .unwrap(),
        NodeId(9)
    );
    assert_eq!(sent.lock().unwrap().len(), 2);

    let mut connection = CdpConnection::new(transport.boxed());
    let result = addressed_engine(&mut connection, role)
        .act(&tab, target, action, ActOptions::default(), deadline())
        .unwrap_err();
    assert_eq!(connection.input_sends(), 0);
    result
}

#[test]
fn check_and_uncheck_require_a_checked_state_only_in_act() {
    for (checked, role, verb, kind) in [
        (true, "button", "check", "a button"),
        (false, "link", "uncheck", "a link"),
    ] {
        let result = act_on_id(
            role,
            Action::SetChecked(checked),
            ready(start_watch(ready(ready(address(role))))),
        );
        let legacy = AppError::new(
            ErrorCode::ActionNotSupported,
            "DOM node 9 has no checked state",
        )
        .with_disposition(DeliverySemantics::not_delivered());
        assert_wrong_element(
            &result,
            verb,
            kind,
            "a checkbox, radio button, switch, or other control with a checked state",
            &legacy,
        );
    }
}

#[test]
fn upload_on_a_button_without_any_file_input_refuses_only_in_act() {
    let transport = resolved(address("button"))
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"type":"object","value":{"top":3,"candidates":[]}}}),
        )
        .expect("Runtime.releaseObject", json!({}));
    let files =
        vec![std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/conformance/README.md")];
    let result = act_on_id("button", Action::Upload { files }, transport);
    let legacy = AppError::new(ErrorCode::ActionNotSupported,
        "DOM node 9 is not a file input, and there is no <input type=file> on the page, hidden ones included")
        .with_suggestion("Some pages add their file input only after a click: click the upload control, then upload again")
        .with_details(json!({"kind": "no_file_input"}))
        .with_disposition(DeliverySemantics::not_delivered());
    assert_wrong_element(&result, "upload", "a button", "a file input", &legacy);
}

#[test]
fn upload_css_keeps_its_selector_specific_refusal() {
    let address = || {
        proven(ScriptedTransport::new())
            .expect("DOM.getDocument", json!({"root":{"nodeId":1}}))
            .expect("DOM.querySelectorAll", json!({"nodeIds":[2]}))
            .expect(
                "DOM.describeNode",
                json!({"node":{"localName":"img","backendNodeId":9}}),
            )
    };
    let target = Target::Css("img".into());
    let action = Action::Upload { files: Vec::new() };
    let tab = session().target_id;
    let mut connection = CdpConnection::new(address().boxed());
    assert!(
        engine_with_id(&mut connection)
            .resolve(&tab, &target, Some(&action), deadline())
            .is_ok()
    );
    let mut connection = CdpConnection::new(address().boxed());
    let result = engine_with_id(&mut connection)
        .act(&tab, target, action, ActOptions::default(), deadline())
        .unwrap_err();
    let legacy = AppError::new(ErrorCode::InvalidArgs, "CSS must target a file input")
        .with_details(json!({"kind":"upload_css_not_file_input"}))
        .with_suggestion("Select an input[type=file], or use the visible upload control's name or ref without css=")
        .with_disposition(DeliverySemantics::not_delivered());
    assert_eq!(result.code, RefusalCode::UploadCssNotFileInput);
    assert_eq!(
        serde_json::to_vec(result.legacy.as_ref().unwrap()).unwrap(),
        serde_json::to_vec(&legacy).unwrap()
    );
    assert_eq!(connection.input_sends(), 0);
}

#[test]
fn whole_value_inputs_and_input_parts_report_what_the_action_takes() {
    let cases = [
        (
            Action::Type { text: "3".into() },
            "type",
            json!({"whole":"date"}),
            "cdp_whole_value_input",
            "a date input",
            "a text field",
            "type adds text to a text field; use fill for a number/date input (this is a date input)",
        ),
        (
            Action::Append { text: "3".into() },
            "append",
            json!({"whole":"date"}),
            "cdp_whole_value_input",
            "a date input",
            "a text field",
            "type adds text to a text field; use fill for a number/date input (this is a date input)",
        ),
        (
            Action::Fill { text: "3".into() },
            "fill",
            json!({"partOf":"date"}),
            "cdp_input_part",
            "a part of a date input",
            "a whole input",
            "DOM node 9 is one part of a date input and has no value of its own",
        ),
    ];
    for (action, verb, probe, tag, kind, expected, message) in cases {
        let transport = resolved(start_watch(ready(address("textfield"))))
            .expect("Runtime.callFunctionOn", json!({"result":{"value":probe}}))
            .expect("Runtime.releaseObject", json!({}));
        let result = act_on_id("textfield", action, transport);
        let mut legacy = AppError::new(ErrorCode::ActionNotSupported, message)
            .with_details(json!({"kind":tag,"backend_node_id":9,"input_type":"date"}))
            .with_disposition(DeliverySemantics::not_delivered());
        if verb == "fill" {
            legacy = legacy.with_suggestion(
                "Fill the date input itself in its format, YYYY-MM-DD, for example 2026-11-08",
            );
        }
        assert_wrong_element(&result, verb, kind, expected, &legacy);
    }
}

#[test]
fn select_on_a_non_select_preserves_the_legacy_error() {
    let address = || {
        proven(ScriptedTransport::new())
            .expect("Accessibility.getPartialAXTree", identity("Save", false))
    };
    let tab = session().target_id;
    let target = Target::Id(NodeId(9));
    let action = Action::Select {
        option: "One".into(),
    };
    let mut connection = CdpConnection::new(address().boxed());
    let mut engine = engine_with_id(&mut connection);
    engine
        .identities
        .entry(tab.clone())
        .or_default()
        .insert(NodeId(9), ("button".into(), Some("Save".into())));
    assert_eq!(
        engine
            .resolve(&tab, &target, Some(&action), deadline())
            .unwrap(),
        NodeId(9)
    );

    let transport = resolved(start_watch(ready(address())))
        .expect(
            "Runtime.callFunctionOn",
            json!({"result":{"value":{"error":"not a select"}}}),
        )
        .expect("Runtime.releaseObject", json!({}));
    let sent = transport.sent_log();
    let mut connection = CdpConnection::new(transport.boxed());
    let mut engine = engine_with_id(&mut connection);
    engine
        .identities
        .entry(tab.clone())
        .or_default()
        .insert(NodeId(9), ("button".into(), Some("Save".into())));
    let result = engine
        .act(&tab, target, action, ActOptions::default(), deadline())
        .unwrap_err();
    let legacy = tabref_core::AppError::new(
        tabref_core::ErrorCode::ActionNotSupported,
        "DOM node 9 is not a <select>",
    )
    .with_disposition(tabref_core::DeliverySemantics::not_delivered());
    assert_eq!(result.code, RefusalCode::TargetKind);
    assert_eq!(result.candidates, [NodeId(9)]);
    assert_eq!(
        result.details,
        json!({
            "kind": "target_kind",
            "verb": "select",
            "target_kind": "a button",
            "expected": "a select",
        }),
    );
    assert_eq!(
        serde_json::to_vec(&result.legacy.unwrap()).unwrap(),
        serde_json::to_vec(&legacy).unwrap()
    );
    assert_eq!(
        sent.lock().unwrap().last().unwrap()["method"],
        "Runtime.releaseObject"
    );
}
