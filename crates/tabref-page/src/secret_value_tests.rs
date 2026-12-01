use serde_json::json;

use super::*;
use crate::outline::form_state::FormState;
use crate::outline::node_kind::NodeKind;

fn element(tag: &str, attrs: &[(&str, &str)]) -> DomNode {
    DomNode {
        parent: None,
        children: Vec::new(),
        kind: NodeKind::Element(tag.to_owned()),
        backend_id: 1,
        attrs: attrs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        layout: None,
        form: FormState::default(),
    }
}

fn input_of(kind: &str) -> SecretFacts<'_> {
    SecretFacts {
        input_type: Some(kind),
        ..SecretFacts::default()
    }
}

#[test]
fn only_password_inputs_are_secret_by_type() {
    assert!(input_of("password").is_secret());
    assert!(input_of(" PassWord ").is_secret());
    for kind in ["text", "email", "search", "", "hidden", "passwords"] {
        assert!(!input_of(kind).is_secret(), "{kind}");
    }
}

#[test]
fn a_password_autocomplete_token_is_secret() {
    for tokens in [
        "current-password",
        "section-a NEW-PASSWORD",
        " username current-password ",
    ] {
        let facts = SecretFacts {
            autocomplete: Some(tokens),
            ..input_of("text")
        };
        assert!(facts.is_secret(), "{tokens}");
    }
    let not_input = SecretFacts {
        autocomplete: Some("new-password"),
        ..SecretFacts::default()
    };
    assert!(!not_input.is_secret());
    for tokens in ["username", "one-time-code", "current-passwords", "off"] {
        let facts = SecretFacts {
            autocomplete: Some(tokens),
            ..input_of("text")
        };
        assert!(!facts.is_secret(), "{tokens}");
    }
}

#[test]
fn any_masked_text_style_but_none_is_secret() {
    for style in ["disc", "circle", "square", " DISC "] {
        let facts = SecretFacts {
            text_security: Some(style),
            ..SecretFacts::default()
        };
        assert!(facts.is_secret(), "{style}");
    }
    for style in ["none", "", " NONE "] {
        let facts = SecretFacts {
            text_security: Some(style),
            ..SecretFacts::default()
        };
        assert!(!facts.is_secret(), "{style}");
    }
}

#[test]
fn a_dom_node_is_secret_by_its_facts() {
    assert!(is_secret_field(&element("INPUT", &[("type", "password")])));
    assert!(is_secret_field(&element("INPUT", &[("TYPE", "PASSWORD")])));
    assert!(is_secret_field(&element(
        "INPUT",
        &[("type", "text"), ("autocomplete", "current-password")]
    )));
    assert!(!is_secret_field(&element("INPUT", &[])));
    assert!(!is_secret_field(&element("INPUT", &[("type", "text")])));
    assert!(!is_secret_field(&element(
        "TEXTAREA",
        &[("type", "password")]
    )));
    let mut masked = element("TEXTAREA", &[]);
    masked.form.text_security = Some("disc".to_owned());
    assert!(is_secret_field(&masked));
}

#[test]
fn a_script_reply_is_secret_by_the_facts_it_reports() {
    assert!(reported_secret(
        &json!({ "secret": { "inputType": "password" } })
    ));
    assert!(reported_secret(
        &json!({ "secret": { "inputType": "text", "autocomplete": "new-password" } })
    ));
    assert!(reported_secret(
        &json!({ "secret": { "textSecurity": "disc" } })
    ));
    assert!(!reported_secret(
        &json!({ "secret": { "inputType": "text", "textSecurity": "none" } })
    ));
    assert!(!reported_secret(&json!({ "secret": null })));
    assert!(!reported_secret(&json!({ "inputType": "password" })));
}

#[test]
fn the_facts_function_goes_into_a_page_script() {
    let script = with_secret_facts("function() { return { secret: (__SECRET_FACTS__)(this) }; }");
    assert!(!script.contains("__SECRET_FACTS__"));
    assert!(script.contains("-webkit-text-security"));
}

#[test]
fn only_bullets_are_a_browser_masked_value() {
    assert!(is_browser_masked("•"));
    assert!(is_browser_masked("••••••••••"));
    assert!(!is_browser_masked(""));
    assert!(!is_browser_masked("•a•"));
    assert!(!is_browser_masked("****"));
}

#[test]
fn a_secret_value_is_hidden_at_a_fixed_length_and_empty_stays_empty() {
    assert_eq!(shown_value(true, "hunter2"), HIDDEN_VALUE);
    assert_eq!(shown_value(true, "x"), HIDDEN_VALUE);
    assert_eq!(shown_value(true, &"y".repeat(40)), HIDDEN_VALUE);
    assert_eq!(shown_value(true, ""), "");
    assert_eq!(shown_value(false, "hunter2"), "hunter2");
}
