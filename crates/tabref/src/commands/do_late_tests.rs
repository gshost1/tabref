use serde_json::json;
use tabref_core::AppError;
use tabref_core::contract::legacy::LegacyLate;

use super::{act_options, render_late};

#[test]
fn follows_only_non_final_navigation_capable_actions() {
    for verb in ["click", "double-click", "press"] {
        assert!(act_options(verb, false).follow_late_navigation);
        assert!(!act_options(verb, true).follow_late_navigation);
        assert!(!act_options(verb, false).report_navigation_event);
        assert!(!act_options(verb, true).report_navigation_event);
    }
    for verb in [
        "hover", "fill", "type", "select", "check", "uncheck", "focus", "scroll", "upload",
    ] {
        assert!(!act_options(verb, false).follow_late_navigation);
        assert!(!act_options(verb, true).follow_late_navigation);
    }
}

#[test]
fn followed_navigation_appends_to_the_head_without_changing_the_receipt() {
    let mut text = r#"ok click "Next""#.to_owned() + "\ndialog alert \"Hi\" accepted";
    let receipt = json!({ "action": "click", "delivered": true });
    let mut data = receipt.clone();
    render_late(
        &mut text,
        &mut data,
        "https://example.test/first",
        LegacyLate::Followed {
            url: "https://example.test/next".to_owned(),
            title: "Next page".to_owned(),
        },
    );
    assert_eq!(
        text,
        "ok click \"Next\" -> /next \"Next page\" (after the step settled)\ndialog alert \"Hi\" accepted"
    );
    assert_eq!(data, receipt);
}

#[test]
fn followed_navigation_redacts_the_address_and_address_title() {
    let mut text = "ok click \"Next\"".to_owned();
    let mut data = json!({ "action": "click" });
    render_late(
        &mut text,
        &mut data,
        "https://example.test/first",
        LegacyLate::Followed {
            url: "https://example.test/next".to_owned(),
            title: "example.test/next?ticket=stale".to_owned(),
        },
    );
    assert_eq!(
        text,
        "ok click \"Next\" -> /next \"example.test/next?ticket=REDACTED\" (after the step settled)"
    );
    let mut text = "ok press Enter".to_owned();
    render_late(
        &mut text,
        &mut data,
        "https://example.test/first",
        LegacyLate::Followed {
            url: "https://example.test/next?otp=code#!code=credential".to_owned(),
            title: "Next page".to_owned(),
        },
    );
    assert_eq!(
        text,
        "ok press Enter -> /next?otp=REDACTED \"Next page\" (after the step settled)"
    );
    assert_eq!(data, json!({ "action": "click" }));
}

#[test]
fn failed_followup_is_a_note_not_an_action_failure() {
    let mut text = "ok press Enter".to_owned();
    let mut data = json!({ "action": "press", "delivered": true });
    render_late(
        &mut text,
        &mut data,
        "",
        LegacyLate::Failed {
            error: AppError::internal("page unavailable"),
        },
    );
    let note = "could not read where the step led (page unavailable); run tabref snap to see it";
    assert_eq!(text, format!("ok press Enter\nnote: {note}"));
    assert_eq!(
        data,
        json!({ "action": "press", "delivered": true, "report_error": note })
    );
}
