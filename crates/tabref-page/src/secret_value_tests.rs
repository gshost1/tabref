use serde_json::json;

use super::*;
use crate::ElementToken;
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

fn token(backend: i64) -> ElementToken {
    ElementToken {
        target_id: "reply-tab".to_owned(),
        frame_id: "F".to_owned(),
        loader_id: "L".to_owned(),
        backend_node_id: backend,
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

fn doc<'a>(tab: &'a str, loader: &'a str) -> DocKey<'a> {
    DocKey::new(tab, Some(loader))
}

#[test]
fn a_field_seen_as_a_password_stays_secret_after_a_toggle() {
    assert!(input_of("password").is_secret_in(doc("facts-tab", "L"), 9));
    assert!(input_of("text").is_secret_in(doc("facts-tab", "L"), 9));
    assert!(!input_of("text").is_secret_in(doc("facts-tab", "L"), 10));
    assert!(!input_of("text").is_secret_in(doc("facts-other-tab", "L"), 9));
    assert!(!input_of("text").is_secret_in(doc("facts-tab", "next-page"), 9));
    assert!(!SecretFacts::default().is_secret_in(doc("facts-tab", "L"), 9));
}

#[test]
fn only_a_current_password_autocomplete_makes_an_input_secret() {
    let completed = |kind, autocomplete| SecretFacts {
        input_type: kind,
        autocomplete: Some(autocomplete),
        ..SecretFacts::default()
    };
    assert!(completed(Some("text"), "current-password").is_secret());
    assert!(completed(Some("text"), "username CURRENT-PASSWORD").is_secret());
    assert!(!completed(Some("text"), "new-password").is_secret());
    assert!(!completed(Some("text"), "current-passwords").is_secret());
    assert!(!completed(None, "current-password").is_secret());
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
    let tab = doc("dom-node-tab", "L");
    assert!(is_secret_field(
        tab,
        &element("INPUT", &[("type", "password")])
    ));
    let mut city = element(
        "INPUT",
        &[("type", "text"), ("autocomplete", "new-password")],
    );
    city.backend_id = 2;
    assert!(!is_secret_field(tab, &city));
    assert!(!is_secret_field(
        doc("other-dom-tab", "L"),
        &element("INPUT", &[])
    ));
    let mut revealed = element(
        "INPUT",
        &[("type", "text"), ("autocomplete", "current-password")],
    );
    revealed.backend_id = 3;
    assert!(is_secret_field(tab, &revealed));
    assert!(!is_secret_field(
        tab,
        &element("TEXTAREA", &[("type", "password")])
    ));
    let mut masked = element("TEXTAREA", &[]);
    masked.form.text_security = Some("disc".to_owned());
    assert!(is_secret_field(tab, &masked));
}

#[test]
fn a_script_reply_is_secret_by_the_facts_it_reports() {
    let city = json!({ "secret": { "inputType": "text", "autocomplete": "new-password" } });
    assert!(!reported_secret(&city, &token(2)));
    let plain = json!({ "secret": { "inputType": "text", "textSecurity": "none" } });
    assert!(!reported_secret(&plain, &token(2)));
    assert!(!reported_secret(&json!({ "secret": null }), &token(2)));
    assert!(!reported_secret(
        &json!({ "inputType": "password" }),
        &token(2)
    ));
    let masked = json!({ "secret": { "textSecurity": "disc" } });
    assert!(reported_secret(&masked, &token(1)));
    let password = json!({ "secret": { "inputType": "password" } });
    assert!(reported_secret(&password, &token(3)));
    let toggled = json!({ "secret": { "inputType": "text" } });
    assert!(reported_secret(&toggled, &token(3)));
    assert!(reported_secret(&json!({}), &token(3)));
    let mut elsewhere = token(3);
    elsewhere.loader_id = "next-page".to_owned();
    assert!(!reported_secret(&toggled, &elsewhere));
    let revealed = json!({ "secret": { "inputType": "text", "autocomplete": "current-password" } });
    assert!(reported_secret(&revealed, &token(4)));
}

#[test]
fn the_facts_function_goes_into_a_page_script() {
    let script = with_secret_facts("function() { return { secret: (__SECRET_FACTS__)(this) }; }");
    assert!(!script.contains("__SECRET_FACTS__"));
    assert!(script.contains("-webkit-text-security"));
}

#[test]
fn every_run_of_two_or_more_bullets_becomes_the_fixed_mask() {
    assert_eq!(hide_bullet_runs("••"), HIDDEN_VALUE);
    assert_eq!(hide_bullet_runs("••••••••••"), HIDDEN_VALUE);
    assert_eq!(
        hide_bullet_runs("PIN ••• and ••"),
        format!("PIN {HIDDEN_VALUE} and {HIDDEN_VALUE}")
    );
    assert_eq!(hide_bullet_runs("•"), "•");
    assert_eq!(hide_bullet_runs("Rate • 4.5"), "Rate • 4.5");
    assert_eq!(
        hide_bullet_runs("a • b ••• c•"),
        format!("a • b {HIDDEN_VALUE} c•")
    );
    assert_eq!(hide_bullet_runs(""), "");
    assert_eq!(hide_bullet_runs("****"), "****");
}

#[test]
fn a_secret_value_is_hidden_at_a_fixed_length_and_empty_stays_empty() {
    assert_eq!(shown_value(true, "hunter2"), HIDDEN_VALUE);
    assert_eq!(shown_value(true, "x"), HIDDEN_VALUE);
    assert_eq!(shown_value(true, &"y".repeat(40)), HIDDEN_VALUE);
    assert_eq!(shown_value(true, ""), "");
    assert_eq!(shown_value(false, "hunter2"), "hunter2");
}
