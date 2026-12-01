use super::*;
use crate::outline::form_state::FormState;
use crate::outline::node_kind::NodeKind;

fn input(kind: &str) -> DomNode {
    DomNode {
        parent: None,
        children: Vec::new(),
        kind: NodeKind::Element("INPUT".to_owned()),
        backend_id: 1,
        attrs: vec![
            ("type".to_owned(), kind.to_owned()),
            ("placeholder".to_owned(), "Your  password".to_owned()),
            ("value".to_owned(), "attrsecret9".to_owned()),
        ],
        layout: None,
        form: FormState::default(),
    }
}

#[test]
fn a_password_value_attribute_is_never_searched() {
    let texts: Vec<String> = attribute_text(
        DocKey::new("attribute-secret-tab", Some("L")),
        &input("password"),
    )
    .collect();
    assert_eq!(texts, ["Your password"]);
}

#[test]
fn other_inputs_keep_their_value_attribute() {
    let texts: Vec<String> = attribute_text(
        DocKey::new("attribute-plain-tab", Some("L")),
        &input("text"),
    )
    .collect();
    assert_eq!(texts, ["Your password", "attrsecret9"]);
}
