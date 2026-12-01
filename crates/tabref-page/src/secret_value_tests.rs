use serde_json::json;

use super::*;
use crate::outline::form_state::FormState;
use crate::outline::node_kind::NodeKind;

fn input(attrs: &[(&str, &str)]) -> DomNode {
    DomNode {
        parent: None,
        children: Vec::new(),
        kind: NodeKind::Element("INPUT".to_owned()),
        backend_id: 1,
        attrs: attrs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        layout: None,
        form: FormState::default(),
    }
}

#[test]
fn only_password_inputs_are_secret() {
    assert!(is_secret_input_type("password"));
    assert!(is_secret_input_type(" PassWord "));
    for kind in ["text", "email", "search", "", "hidden", "passwords"] {
        assert!(!is_secret_input_type(kind), "{kind}");
    }
}

#[test]
fn a_dom_node_is_secret_by_its_tag_and_type() {
    assert!(is_secret_field(&input(&[("type", "password")])));
    assert!(is_secret_field(&input(&[("TYPE", "PASSWORD")])));
    assert!(!is_secret_field(&input(&[])));
    assert!(!is_secret_field(&input(&[("type", "text")])));
    let mut textarea = input(&[("type", "password")]);
    textarea.kind = NodeKind::Element("TEXTAREA".to_owned());
    assert!(!is_secret_field(&textarea));
}

#[test]
fn a_script_reply_is_secret_by_its_input_type() {
    assert!(reported_secret(&json!({ "inputType": "password" })));
    assert!(!reported_secret(&json!({ "inputType": "text" })));
    assert!(!reported_secret(&json!({ "inputType": null })));
    assert!(!reported_secret(&json!({})));
}

#[test]
fn a_secret_value_is_hidden_at_a_fixed_length_and_empty_stays_empty() {
    assert_eq!(shown_value(true, "hunter2"), HIDDEN_VALUE);
    assert_eq!(shown_value(true, "x"), HIDDEN_VALUE);
    assert_eq!(shown_value(true, &"y".repeat(40)), HIDDEN_VALUE);
    assert_eq!(shown_value(true, ""), "");
    assert_eq!(shown_value(false, "hunter2"), "hunter2");
}
