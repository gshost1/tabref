use super::ActOptions;
use super::legacy::{LegacyChecked, LegacyReport, LegacyScrollHead};
use super::serde_tests::round_trip;

#[test]
fn action_options_and_legacy_receipt_fields_round_trip() {
    assert!(ActOptions::default().follow_late_navigation);
    assert!(ActOptions::default().report_navigation_event);
    round_trip(ActOptions::default());
    round_trip(ActOptions {
        follow_late_navigation: false,
        report_navigation_event: false,
    });
    let old_options: ActOptions =
        serde_json::from_str(r#"{"follow_late_navigation":false}"#).unwrap();
    assert!(old_options.report_navigation_event);
    let checked = LegacyChecked {
        state: "checked".into(),
        already: true,
    };
    let scroll_head = LegacyScrollHead {
        steps: 60,
        found: true,
        capped: false,
        end_confirmed: true,
    };
    round_trip(checked.clone());
    round_trip(scroll_head.clone());
    round_trip(LegacyReport {
        url_before: "https://example.test/".into(),
        point: Some((1.25, 2.5)),
        checked: Some(checked),
        scroll_head: Some(scroll_head),
        focus_background: true,
        known: vec!["element token".into()],
        ..LegacyReport::default()
    });
}
