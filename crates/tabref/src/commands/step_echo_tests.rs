use serde_json::json;
use tabref_core::contract::HIDDEN_VALUE;
use tabref_core::{AppError, DeliverySemantics, ErrorCode};

use super::{hidden_target_error, with_hidden_text};
use crate::commands::do_step::split_value;
use crate::commands::step_words::split_steps;

fn hidden(line: &str) -> String {
    with_hidden_text(split_steps(line).unwrap().remove(0)).source
}

#[test]
fn a_fill_or_type_step_echoes_a_plain_target_and_never_its_text() {
    assert_eq!(
        hidden(r#"fill "Password" hunter2"#),
        format!(r#"fill "Password" {HIDDEN_VALUE}"#)
    );
    assert_eq!(
        hidden("TYPE e4 \"hunter 2\""),
        format!("TYPE e4 {HIDDEN_VALUE}")
    );
    assert_eq!(
        hidden(r#"fill textbox "Password" zebra quartz"#),
        format!(r#"fill textbox "Password" {HIDDEN_VALUE}"#)
    );
}

#[test]
fn a_target_that_may_hold_the_text_is_not_echoed() {
    assert_eq!(
        hidden("fill Password hunter2"),
        format!("fill {HIDDEN_VALUE}")
    );
    assert_eq!(
        hidden("fill Password zebra quartz violin"),
        format!("fill {HIDDEN_VALUE}")
    );
    assert_eq!(
        hidden(r#"fill "Password" in "Login" two words"#),
        format!("fill {HIDDEN_VALUE}")
    );
    assert_eq!(hidden("type hunter2"), format!("type {HIDDEN_VALUE}"));
    assert_eq!(
        hidden(r#"fill Nope "correct horse" battery"#),
        format!("fill {HIDDEN_VALUE}")
    );
    assert_eq!(
        hidden(r#"fill textbox "Password" battery"#),
        format!(r#"fill textbox "Password" {HIDDEN_VALUE}"#)
    );
}

#[test]
fn a_hidden_step_still_runs_with_its_text() {
    let step = with_hidden_text(split_steps("fill Password hunter2").unwrap().remove(0));
    let (aim, value) = split_value(&step).unwrap();
    assert_eq!(
        (aim[0].text.as_str(), value.as_str()),
        ("Password", "hunter2")
    );
}

#[test]
fn a_waited_value_and_what_follows_it_are_never_echoed() {
    assert_eq!(
        hidden(r#"expect "Password" is "value=zebra quartz""#),
        format!(r#"expect "Password" is value={HIDDEN_VALUE}"#)
    );
    assert_eq!(
        hidden(r#"expect "Password" is value=zebra quartz"#),
        format!(r#"expect "Password" is value={HIDDEN_VALUE}"#)
    );
    assert_eq!(
        hidden("wait e4 is VALUE=x"),
        format!("wait e4 is value={HIDDEN_VALUE}")
    );
    assert_eq!(
        hidden(r#"expect "Pw is value=zebra quartz""#),
        format!(r#"expect "Pw is value={HIDDEN_VALUE}""#)
    );
    assert_eq!(
        hidden(r#"wait "Pw is value=zebra""#),
        format!(r#"wait "Pw is value={HIDDEN_VALUE}""#)
    );
    assert_eq!(
        hidden(r#"expect Pw "is value=zebra""#),
        format!(r#"expect Pw "is value={HIDDEN_VALUE}""#)
    );
    assert_eq!(
        hidden(r#"expect gone "Pw value=zebra""#),
        format!(r#"expect gone "Pw value={HIDDEN_VALUE}""#)
    );
    assert_eq!(
        hidden(r#"expect "User" is enabled"#),
        r#"expect "User" is enabled"#
    );
}

#[test]
fn other_steps_keep_their_source() {
    assert_eq!(hidden(r#"click "Sign in""#), r#"click "Sign in""#);
    assert_eq!(hidden("select Plan Pro"), "select Plan Pro");
}

#[test]
fn a_hidden_target_error_keeps_its_code_and_names_no_word() {
    let error = AppError::new(ErrorCode::InvalidArgs, "unexpected 'zebra' in the target")
        .with_suggestion("quote zebra quartz")
        .with_details(json!({ "kind": "locate_syntax", "closest": ["zebra"] }))
        .with_disposition(DeliverySemantics::not_delivered());
    let hidden = hidden_target_error("fill", error);
    assert_eq!(hidden.code, ErrorCode::InvalidArgs);
    assert_eq!(hidden.disposition, DeliverySemantics::not_delivered());
    assert_eq!(hidden.details, Some(json!({ "kind": "locate_syntax" })));
    let text = format!("{} {:?}", hidden.message, hidden.suggestion);
    assert!(
        !text.contains("zebra") && !text.contains("quartz"),
        "{text}"
    );
}

#[test]
fn an_open_step_echoes_its_address_with_secret_values_redacted() {
    assert_eq!(
        hidden("open https://a.test/cb?code=abc&state=1#access_token=xyz"),
        "open https://a.test/cb?code=REDACTED&state=1"
    );
    assert_eq!(
        hidden(r#"OPEN "https://a.test/?Token=abc" --new-tab"#),
        r#"OPEN "https://a.test/?Token=REDACTED" --new-tab"#
    );
    assert_eq!(
        hidden("goto https://a.test/cb?code=abc"),
        "goto https://a.test/cb?code=REDACTED"
    );
    assert_eq!(
        hidden("open https://a.test/?q=rust#top"),
        "open https://a.test/?q=rust#top"
    );
}
